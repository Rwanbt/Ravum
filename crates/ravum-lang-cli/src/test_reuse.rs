//! Reuse of a successful `ravum-lang test` run of identical inputs (DEC-1230-4).
//!
//! Only when every declared test is pure, so nothing but the inputs can change
//! its verdict: no effect beyond `alloc` and `panic`, and a program with no
//! `unsafe`, `extern` or native library. The key is the whole program (every
//! source, dependency and option), the toolchain and this executable: there is
//! no per-test selection, any change runs everything again. One entry per
//! project, in the per-user cache; a failure removes it. A reused test is never
//! reported as executed. Any doubt means a normal run.

use std::fs;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use ravum_lang_sema::facts::Effect;
use serde_json::json;

use crate::pipeline::{self, BuildOptions, Frontend};
use crate::{user_cache, util};

pub struct Entry {
    file: PathBuf,
    key: String,
    /// The declared tests, all pure; `None` when this run must not be reused.
    tests: Option<Vec<String>>,
}

/// The declared tests, only if the verdict of each one depends on the sources.
fn pure_tests(frontend: &Frontend) -> Option<Vec<String>> {
    let signatures = &frontend.checked.as_ref()?.facts.fn_sigs;
    if !frontend.pkg.natives.is_empty()
        || signatures
            .values()
            .any(|sig| sig.is_extern || sig.is_unsafe)
    {
        return None;
    }
    let mut names = Vec::new();
    for sig in signatures.values().filter(|sig| sig.is_test) {
        let pure = sig
            .effects
            .effects
            .iter()
            .all(|effect| matches!(effect, Effect::Alloc | Effect::Panic));
        if !pure {
            return None;
        }
        let path = sig.rust_path.as_str();
        names.push(path.strip_prefix("crate::").unwrap_or(path).to_string());
    }
    names.sort();
    (!names.is_empty() && names.len() == pipeline::counts_for(frontend).tests).then_some(names)
}

/// A rebuilt compiler must not trust the verdicts of another one.
fn executable() -> Option<String> {
    let path = std::env::current_exe().ok()?;
    let meta = fs::metadata(&path).ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(format!(
        "{} {} {}",
        path.display(),
        meta.len(),
        modified.as_nanos()
    ))
}

impl Entry {
    /// `None`: no cache (CI, switched off, refused location, unknown toolchain).
    pub fn open(frontend: &Frontend, options: &BuildOptions) -> Option<Entry> {
        let off = std::env::var("RAVUM_TEST_CACHE").is_ok_and(|value| value == "0");
        if off || options.release || !user_cache::enabled() {
            return None;
        }
        let identity = pipeline::build_identity(frontend, options);
        if identity.rustc == "unknown" {
            return None;
        }
        let root = frontend.root();
        let dir = user_cache::verdicts_dir(&root)?;
        let project = fs::canonicalize(&root).ok()?;
        let hash = |text: String| ravum_lang_sema::loader::sha256_hex(text.as_bytes());
        let name = hash(format!("{}\n{}", project.display(), identity.target));
        Some(Entry {
            file: dir.join(&name[..16]),
            key: hash(format!(
                "1\n{}\n{}\n{}",
                identity.digest,
                pipeline::rustc_command(),
                executable()?
            )),
            tests: pure_tests(frontend),
        })
    }

    /// The tests an earlier run of the same inputs passed.
    pub fn passed(&self) -> Option<&[String]> {
        let tests = self.tests.as_deref()?;
        if !fs::symlink_metadata(&self.file).ok()?.is_file() {
            return None;
        }
        let stored: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&self.file).ok()?).ok()?;
        (stored == self.content(tests)).then_some(tests)
    }

    fn content(&self, tests: &[String]) -> serde_json::Value {
        json!({ "key": self.key, "tests": tests })
    }

    /// Every declared test ran and passed.
    pub fn store(&self) {
        if let Some(tests) = &self.tests {
            let text = self.content(tests).to_string();
            if let Err(message) = util::write_bytes_atomic(&self.file, text.as_bytes()) {
                util::diag(format_args!("warning: test result not cached: {message}\n"));
            }
        }
    }

    pub fn forget(&self) {
        let _ = fs::remove_file(&self.file);
    }
}
