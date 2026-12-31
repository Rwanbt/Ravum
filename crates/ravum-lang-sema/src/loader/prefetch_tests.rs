//! The parallel pre-parse never changes what a load returns: every case is
//! loaded with one thread (the loader alone) and with several.

use super::prefetch::declared_modules;
use super::*;
use crate::threads::{bounded, memory_limited, TEST_WORKERS};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "ravum-prefetch-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, rel: &str, text: &str) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn manifest(name: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n")
}

/// Everything a load returns except the time it took.
fn load(path: &Path, workers: usize, options: &LoadOptions, cache: &mut ParseCache) -> String {
    // Every load starts from the same disk: the previous one wrote a lockfile.
    let _ = fs::remove_file(path.join("ravum.lock"));
    TEST_WORKERS.with(|w| w.set(Some(workers)));
    let mut out = load_package_with_parse_cache(path, options, cache);
    TEST_WORKERS.with(|w| w.set(None));
    out.parse_time = Duration::ZERO;
    assert!(cache.prefetched.is_empty());
    format!("{out:#?}")
}

/// Load `path` both ways and return how many parses came from the threads.
fn same(path: &Path, options: &LoadOptions) -> u64 {
    let mut sequential = ParseCache::new();
    let expected = load(path, 1, options, &mut sequential);
    assert_eq!(sequential.prefetch_used, 0);
    let mut parallel = ParseCache::new();
    let found = load(path, 4, options, &mut parallel);
    assert!(
        found == expected,
        "{}: {found}\n!=\n{expected}",
        path.display()
    );
    assert_eq!(
        (sequential.hits, sequential.misses),
        (parallel.hits, parallel.misses)
    );
    parallel.prefetch_used
}

fn copy_tree(from: &Path, to: &Path, found: &mut Vec<PathBuf>) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            if !matches!(entry.file_name().to_str(), Some("target" | ".ravum")) {
                copy_tree(&entry.path(), &target, found);
            }
        } else if kind.is_file() {
            fs::copy(entry.path(), &target).unwrap();
            if entry.file_name() == MANIFEST_NAME {
                found.push(to.to_path_buf());
            } else if target.extension().is_some_and(|e| e == "rv") {
                found.push(target);
            }
        }
    }
}

/// A copy of the packages and files of the repository (loading writes
/// lockfiles).
pub(crate) fn corpus() -> (Temp, Vec<PathBuf>) {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = Temp::new();
    let mut targets = Vec::new();
    for dir in ["conformance", "examples", "fixtures"] {
        copy_tree(&repository.join(dir), &temp.0.join(dir), &mut targets);
    }
    assert!(targets.len() > 500, "{}", targets.len());
    (temp, targets)
}

#[test]
fn repository_corpus_loads_identically() {
    let (_temp, targets) = corpus();
    let used: u64 = targets
        .iter()
        .map(|target| same(target, &LoadOptions::default()))
        .sum();
    assert!(used > 0);
}

/// Nested and inline modules, errors in several files, and every way a guess
/// of the next file id can be wrong.
fn awkward_package() -> Temp {
    let temp = Temp::new();
    temp.file(
        "p/ravum.toml",
        &format!(
            "{}\n[dependencies]\nutil = {{ path = \"../util\" }}\n",
            manifest("p")
        ),
    );
    temp.file("util/ravum.toml", &manifest("util"));
    temp.file("util/src/lib.rv", "mod inner;\npub fn u() {}\n");
    temp.file("util/src/inner.rv", "pub fn i( {}\n");
    temp.file(
        "p/src/main.rv",
        "// mod commented;\n/* mod block; */\nmod a;\nmod missing;\nmod b;\nmod a;\n\
         mod inline { mod deep; }\nmod c;\nfn main() { let s = \"mod text;\"; }\n",
    );
    temp.file("p/src/a/mod.rv", "mod child;\nfn x( {\n");
    temp.file(
        "p/src/a/child.rv",
        "fn y() { let = ; }\n#[derive(X)]\nfn z() {}\n",
    );
    temp.file("p/src/b.rv", &"fn ) ;\n".repeat(150));
    temp.file("p/src/inline/deep.rv", "mod main;\nfn d() {}\n");
    temp.file("p/src/inline/main.rv", "fn m() {}\n");
    temp.file("p/src/c.rv", "fn c() { $ }\n");
    temp
}

#[test]
fn errors_in_several_files_keep_their_order_and_ids() {
    let temp = awkward_package();
    let package = temp.0.join("p");
    assert!(same(&package, &LoadOptions::default()) > 1);
    // A session table that already numbered some of the files, and an
    // unsaved buffer that declares one more module.
    let canonical = |rel: &str| fs::canonicalize(package.join(rel)).unwrap();
    let options = LoadOptions {
        file_ids: Some(BTreeMap::from([
            (canonical("src/b.rv"), 1),
            (canonical("src/c.rv"), 40),
        ])),
        overrides: BTreeMap::from([(canonical("src/c.rv"), "mod extra;\nfn c( {\n".to_string())]),
        ..LoadOptions::default()
    };
    temp.file("p/src/extra.rv", "fn e() { ! }\n");
    same(&package, &options);
}

#[test]
fn a_retained_cache_is_not_parsed_again() {
    let temp = awkward_package();
    let package = temp.0.join("p");
    let options = LoadOptions::default();
    let mut sequential = ParseCache::new();
    let mut parallel = ParseCache::new();
    for edit in [None, Some("fn c() {}\n")] {
        if let Some(text) = edit {
            temp.file("p/src/c.rv", text);
        }
        assert_eq!(
            load(&package, 4, &options, &mut parallel),
            load(&package, 1, &options, &mut sequential)
        );
        assert_eq!(
            (sequential.hits, sequential.misses),
            (parallel.hits, parallel.misses)
        );
    }
}

#[test]
fn the_file_limit_is_unchanged() {
    let temp = awkward_package();
    TEST_SOURCE_FILE_LIMIT.with(|limit| limit.set(Some(4)));
    same(&temp.0.join("p"), &LoadOptions::default());
    TEST_SOURCE_FILE_LIMIT.with(|limit| limit.set(None));
}

#[test]
fn declarations_are_read_outside_comments_and_literals() {
    let text = "mod a; pub mod b ; // mod c;\n/* mod d; */ \"mod e; \\\" mod f;\" '\"' \
                mod g; mod h { } modx i; a_mod j; mod";
    assert_eq!(declared_modules(text), ["a", "b", "g"]);
}

#[test]
fn threads_are_bounded_by_the_machine_and_the_user() {
    assert_eq!(bounded(16, None), 8);
    assert_eq!(bounded(4, None), 4);
    assert_eq!(bounded(16, Some("1")), 1);
    assert_eq!(bounded(4, Some("64")), 4);
    assert_eq!(bounded(16, Some("0")), 8);
    assert_eq!(bounded(16, Some("many")), 8);
}

#[test]
fn a_memory_limit_is_recognised() {
    let limits = |data: &str, address: &str| {
        format!(
            "Limit                     Soft Limit           Hard Limit           Units\n\
             Max data size             {data:<21}unlimited            bytes\n\
             Max stack size            8388608              unlimited            bytes\n\
             Max address space         {address:<21}unlimited            bytes\n"
        )
    };
    assert!(!memory_limited(&limits("unlimited", "unlimited")));
    assert!(memory_limited(&limits("unlimited", "409600000")));
    assert!(memory_limited(&limits("409600000", "unlimited")));
}
