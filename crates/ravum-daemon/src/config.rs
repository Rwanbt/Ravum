//! Build context, toolchain identity, priority and daemon configuration.
//!
//! A result is valid only for one `(source content, build context, toolchain)`
//! triple. All three are reduced to SHA-256 identities *before* any compilation
//! so cache invalidation is a pure identity comparison, never a guess.

use crate::auto_gc::AutoGcPolicy;
use crate::error::{DaemonError, Result};
use crate::hash::push_field;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Version of the daemon's on-disk cache/snapshot formats. Changing any stored
/// schema requires bumping this constant so old entries are misses, not
/// misinterpreted data.
pub const DAEMON_SCHEMA_VERSION: u32 = 1;

/// Version of the analysis pipeline itself (arguments, normalization rules).
/// Included in cache identities: a daemon upgrade invalidates cached verdicts.
pub const ANALYSIS_ENGINE_VERSION: &str = "rustc-cli/metadata-v2";

/// Hard limits that keep one runaway request from exhausting the reference
/// machine. They are contract limits: requests above them are rejected before
/// any filesystem write or process spawn.
pub const MAX_FILES_PER_UNIT: usize = 64;
pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_LABEL_BYTES: usize = 256;
pub const MAX_LOGICAL_PATH_BYTES: usize = 512;
pub const MAX_FLAGS: usize = 64;
pub const MAX_FLAG_BYTES: usize = 512;

/// Version of the immutable snapshot manifest. Schema 2 adds content-addressed
/// extern interface artifacts (`externs/<interface_id>.rmeta`) while remaining
/// readable for schema 1 snapshots (which simply have no externs).
pub const SNAPSHOT_MANIFEST_SCHEMA_VERSION: u32 = 2;
/// Hard bounds for the extern artifacts of one build unit.
pub const MAX_EXTERNS_PER_UNIT: usize = 64;
pub const MAX_EXTERN_BYTES: usize = 8 * 1024 * 1024;

/// A rustc extern name is a plain Rust identifier (no `=`/path characters).
pub fn validate_extern_name(name: &str) -> Result<()> {
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return Err(DaemonError::invalid("extern name is empty"));
    };
    if !(first == '_' || first.is_ascii_alphabetic())
        || !characters.all(|c| c == '_' || c.is_ascii_alphanumeric())
    {
        return Err(DaemonError::invalid(format!(
            "extern name {name:?} is not a Rust identifier"
        )));
    }
    Ok(())
}

/// An interface identity is the lowercase SHA-256 of the `.rmeta` bytes.
pub fn validate_interface_id(id: &str) -> Result<()> {
    if id.len() != 64
        || !id
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(DaemonError::invalid(format!(
            "interface id {id:?} is not a 64-character lowercase SHA-256"
        )));
    }
    Ok(())
}

/// Toolchain identity, measured once per daemon through the public `-vV` flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolchainInfo {
    pub release: String,
    pub host: String,
    pub commit_hash: String,
}

impl ToolchainInfo {
    /// Queries `rustc -vV`. Ambient `RUSTFLAGS`/wrapper variables are not
    /// inherited, so the identity cannot be silently distorted by the caller's
    /// shell (same INV-11 discipline as `ravum-rust-adapter`).
    pub fn query(rustc: &Path) -> Result<Self> {
        let output = crate::toolchain::rustc_process(rustc)
            .arg("-vV")
            .output()
            .map_err(|e| {
                DaemonError::toolchain(format!("cannot spawn {} -vV: {e}", rustc.display()))
            })?;
        if !output.status.success() {
            return Err(DaemonError::toolchain(format!(
                "{} -vV exited with {:?}",
                rustc.display(),
                output.status.code()
            )));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let field = |key: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix(key).map(|v| v.trim().to_owned()))
                .unwrap_or_else(|| "unknown".to_owned())
        };
        Ok(ToolchainInfo {
            release: field("release:"),
            host: field("host:"),
            commit_hash: field("commit-hash:"),
        })
    }

    /// Stable identity of this toolchain inside every cache key.
    pub fn id(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"ravum-daemon-toolchain-v1");
        push_field(&mut hasher, self.release.as_bytes());
        push_field(&mut hasher, self.host.as_bytes());
        push_field(&mut hasher, self.commit_hash.as_bytes());
        hex(&hasher.finalize())
    }
}

/// Declared build context of an analysis request. Flags are *part of the
/// semantics*: `-D warnings` changes the result, so it must change the cache
/// key as well.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildContext {
    pub edition: String,
    pub crate_name: String,
    pub crate_type: String,
    pub flags: Vec<String>,
}

impl Default for BuildContext {
    fn default() -> Self {
        Self {
            edition: "2021".to_owned(),
            crate_name: "ravum_unit".to_owned(),
            crate_type: "lib".to_owned(),
            flags: Vec::new(),
        }
    }
}

impl BuildContext {
    /// Rejects a context the daemon cannot honour safely: build flags are
    /// limited to the allow-list of `flags.rs`.
    pub fn validate(&self) -> Result<()> {
        if !is_valid_edition(&self.edition) {
            return Err(DaemonError::invalid(format!(
                "unsupported edition {:?} (expected one of 2015, 2018, 2021, 2024)",
                self.edition
            )));
        }
        if !is_valid_crate_name(&self.crate_name) {
            return Err(DaemonError::invalid(format!(
                "invalid crate_name {:?}: expected [A-Za-z_][A-Za-z0-9_]*",
                self.crate_name
            )));
        }
        if self.crate_type != "lib" && self.crate_type != "rlib" {
            return Err(DaemonError::invalid(format!(
                "unsupported crate_type {:?}: this daemon only emits metadata for library units",
                self.crate_type
            )));
        }
        if self.flags.len() > MAX_FLAGS {
            return Err(DaemonError::invalid(format!(
                "too many build flags ({} > {MAX_FLAGS})",
                self.flags.len()
            )));
        }
        for flag in &self.flags {
            if flag.is_empty() || flag.len() > MAX_FLAG_BYTES {
                return Err(DaemonError::invalid(
                    "empty or oversized build flag".to_owned(),
                ));
            }
            if flag.chars().any(char::is_control) {
                return Err(DaemonError::invalid(
                    "build flags must not contain control characters".to_owned(),
                ));
            }
        }
        crate::flags::validate(&self.flags)
    }

    /// Identity of `(context, toolchain)`, used in the snapshot and cache keys.
    pub fn id(&self, toolchain: &ToolchainInfo) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"ravum-daemon-context-v1");
        push_field(&mut hasher, ANALYSIS_ENGINE_VERSION.as_bytes());
        push_field(&mut hasher, self.edition.as_bytes());
        push_field(&mut hasher, self.crate_name.as_bytes());
        push_field(&mut hasher, self.crate_type.as_bytes());
        for flag in &self.flags {
            push_field(&mut hasher, flag.as_bytes());
        }
        push_field(&mut hasher, toolchain.id().as_bytes());
        hex(&hasher.finalize())
    }
}

fn is_valid_edition(edition: &str) -> bool {
    matches!(edition, "2015" | "2018" | "2021" | "2024")
}

fn is_valid_crate_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    name.len() <= 128 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_') && !name.is_empty()
}

/// Interactive priority. Interactive requests are admitted before background
/// ones when the job gate is saturated; the comparison is explicit so a future
/// scheduler cannot silently reorder them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    /// Bulk/background work: yields to everything else.
    Background,
    /// Default editing-request priority.
    #[default]
    Normal,
    /// Keystroke-latency work; admitted first.
    Interactive,
}

/// Daemon configuration. `work_dir` is the daemon's private directory: user
/// files are never written, only read by the caller before the request.
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    /// `rustc` executable, defaulting to `RAVUM_RUSTC` or `rustc` from `PATH`.
    pub rustc: PathBuf,
    /// Private working directory (snapshots, cache, incremental state, output).
    pub work_dir: PathBuf,
    /// Maximum number of concurrent `rustc` processes. The reference machine
    /// has ~2 Go free: default 1, never above 2 for measurement campaigns.
    pub max_concurrent_jobs: usize,
    /// In-memory L2 cache size; the on-disk cache is content-addressed and
    /// bounded by the filesystem, not by this value.
    pub max_cache_entries: usize,
    /// Cancellation and stale-check polling interval for a running `rustc`.
    pub poll_interval_ms: u64,
    /// Hard wall-clock cap for one analysis; a runaway compile is killed and
    /// reported as `timed_out`.
    pub analysis_timeout_ms: u64,
    /// Test seam: force the toolchain identity instead of querying `rustc`.
    /// Used by the invalidation tests to prove that a toolchain change is a
    /// cache miss without installing a second toolchain.
    pub toolchain_override: Option<ToolchainInfo>,
    /// Opt-in automatic background retention GC. Disabled by default; when
    /// enabled, `Daemon::open` starts one maintenance thread that evaluates the
    /// configured byte thresholds off the analysis path.
    pub auto_gc: AutoGcPolicy,
    /// Refuse to open when the compiler's filesystem access cannot be
    /// restricted. Off by default: the daemon then runs and reports it.
    pub require_sandbox: bool,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            rustc: std::env::var_os("RAVUM_RUSTC")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("rustc")),
            work_dir: PathBuf::from("target").join("ravum-daemon"),
            max_concurrent_jobs: 1,
            max_cache_entries: 256,
            poll_interval_ms: 2,
            analysis_timeout_ms: 30_000,
            toolchain_override: None,
            auto_gc: AutoGcPolicy::default(),
            require_sandbox: false,
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Convenience: identity of `(context, toolchain)` without a daemon instance.
pub fn context_id(context: &BuildContext, toolchain: &ToolchainInfo) -> String {
    context.id(toolchain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toolchain() -> ToolchainInfo {
        ToolchainInfo {
            release: "1.95.0".to_owned(),
            host: "x86_64-pc-windows-msvc".to_owned(),
            commit_hash: "59807616e".to_owned(),
        }
    }

    #[test]
    fn context_identity_changes_with_flags() {
        let tc = toolchain();
        let mut a = BuildContext::default();
        let b = BuildContext::default();
        let id_a = a.id(&tc);
        assert_eq!(id_a, b.id(&tc), "same context must be stable");
        a.flags.push("-D".to_owned());
        a.flags.push("warnings".to_owned());
        assert_ne!(id_a, a.id(&tc), "flags are semantic: identity must change");
    }

    #[test]
    fn context_identity_changes_with_toolchain() {
        let a = BuildContext::default();
        let mut other = toolchain();
        other.release = "1.98.1".to_owned();
        assert_ne!(a.id(&toolchain()), a.id(&other));
    }

    #[test]
    fn reserved_flags_are_rejected() {
        let mut context = BuildContext::default();
        for flag in [
            "--out-dir=elsewhere",
            "--emit=link",
            "--error-format=human",
            "--crate-name=other",
            "-C",
        ] {
            context.flags = vec![flag.to_owned()];
            // `-C` alone is not reserved; it is rejected by rustc, not by us.
            if flag == "-C" {
                continue;
            }
            assert!(
                context.validate().is_err(),
                "reserved flag {flag:?} must be rejected"
            );
        }
        context.flags = vec!["-C".to_owned(), "incremental=/tmp/x".to_owned()];
        assert!(
            context.validate().is_err(),
            "incremental directory is daemon-owned"
        );
        context.flags = vec!["-D".to_owned(), "warnings".to_owned()];
        assert!(context.validate().is_ok(), "legitimate flags must pass");
    }

    #[test]
    fn invalid_crate_name_and_edition_are_rejected() {
        let mut context = BuildContext {
            edition: "1999".to_owned(),
            ..Default::default()
        };
        assert!(context.validate().is_err());
        context.edition = "2021".to_owned();
        context.crate_name = "not-a-name".to_owned();
        assert!(context.validate().is_err());
    }

    #[test]
    fn priority_orders_interactive_first() {
        let mut levels = vec![
            Priority::Normal,
            Priority::Interactive,
            Priority::Background,
        ];
        levels.sort();
        assert_eq!(
            levels,
            vec![
                Priority::Background,
                Priority::Normal,
                Priority::Interactive
            ]
        );
    }
}
#[cfg(test)]
mod flag_allow_list_tests {
    use super::BuildContext;

    fn validate(flags: &[&str]) -> bool {
        BuildContext {
            flags: flags.iter().map(|flag| (*flag).to_owned()).collect(),
            ..Default::default()
        }
        .validate()
        .is_ok()
    }

    #[test]
    fn only_allow_listed_flags_are_accepted() {
        for flags in [
            &["-o/elsewhere/file"][..],
            &["--extern", "name=/elsewhere/lib.so"],
            &["--extern=name=/elsewhere/lib.so"],
            &["-L", "/elsewhere"],
            &["-Clinker=/elsewhere/tool"],
            &["-C", "link-arg=-x"],
            &["-Zunstable-options"],
            &["--sysroot", "/elsewhere"],
            &["--target", "/elsewhere/spec.json"],
            &["--target=spec.json"],
            &["--print=sysroot"],
            &["--cfg", "@args"],
            &["-D", "@args"],
            &["-D"],
            &["src/other.rs"],
        ] {
            assert!(!validate(flags), "{flags:?} must be rejected");
        }
    }

    #[test]
    fn lint_cfg_and_codegen_flags_are_accepted() {
        for flags in [
            &["-D", "warnings"][..],
            &["-Dwarnings", "-Aunused_variables", "-W", "clippy::all"],
            &["--deny=warnings", "--cap-lints", "warn"],
            &["--cfg", "feature=\"std\""],
            &["--cfg=test", "--check-cfg", "cfg(loom)"],
            &["-C", "debug-assertions=off", "-Copt-level=2"],
            &["--target", "wasm32-wasip1"],
        ] {
            assert!(validate(flags), "{flags:?} must be accepted");
        }
    }
}

#[cfg(test)]
mod extern_validation_tests {
    use super::{validate_extern_name, validate_interface_id};

    #[test]
    fn extern_names_are_rust_identifiers_only() {
        assert!(validate_extern_name("core").is_ok());
        assert!(validate_extern_name("ravum_protocol").is_ok());
        assert!(validate_extern_name("_api").is_ok());
        assert!(validate_extern_name("").is_err());
        assert!(validate_extern_name("a-b").is_err());
        assert!(validate_extern_name("a=b").is_err());
        assert!(validate_extern_name("../etc").is_err());
    }

    #[test]
    fn interface_ids_are_lowercase_sha256() {
        assert!(validate_interface_id(&"a".repeat(64)).is_ok());
        assert!(validate_interface_id(&"A".repeat(64)).is_err());
        assert!(validate_interface_id(&"a".repeat(63)).is_err());
        assert!(validate_interface_id(&format!("{}g", "a".repeat(63))).is_err());
    }
}
