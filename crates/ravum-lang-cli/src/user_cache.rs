//! `rustc` incremental state kept per user, outside every project (H-9,
//! DEC-1230-4).
//!
//! `rustc` links the objects it finds in its incremental directory without
//! checking their content, so that directory is trusted input: whoever can write
//! it chooses the code of the next debug build. It is therefore never inside a
//! project, only used when the current user alone can write it, and never used
//! by `--release` or in CI. Any doubt means a build without it.
//!
//! `rustc` only reuses objects when the source and `-o` paths are unchanged, so
//! one [`Slot`] per (project, toolchain, target, options) holds both, under a
//! lock. Unix only: on other systems the access rights are not verified, so no
//! cache is used.

#[cfg(not(unix))]
use std::path::Path;
use std::path::PathBuf;

#[cfg(unix)]
/// `RAVUM_CACHE_DIR`, else the user's cache directory.
fn location() -> Option<PathBuf> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if std::env::var_os("RAVUM_CACHE_DIR").is_some() {
        return absolute("RAVUM_CACHE_DIR");
    }
    let home = absolute("HOME");
    if cfg!(target_os = "macos") {
        return home.map(|home| home.join("Library/Caches/ravum"));
    }
    absolute("XDG_CACHE_HOME")
        .or_else(|| home.map(|home| home.join(".cache")))
        .map(|cache| cache.join("ravum"))
}

/// Set by CI services; any value but empty, `0` or `false` means CI.
const CI_VARIABLES: [&str; 8] = [
    "CI",
    "BUILDKITE",
    "CODEBUILD_BUILD_ID",
    "GITHUB_ACTIONS",
    "GITLAB_CI",
    "JENKINS_URL",
    "TEAMCITY_VERSION",
    "TF_BUILD",
];

/// Debug builds use the cache unless `RAVUM_INCREMENTAL=0` or in CI.
pub fn enabled() -> bool {
    let off = |value: &str| value == "0" || value.eq_ignore_ascii_case("false");
    cfg!(unix)
        && !std::env::var("RAVUM_INCREMENTAL").is_ok_and(|value| off(&value))
        && !CI_VARIABLES.iter().any(|name| {
            std::env::var_os(name)
                .is_some_and(|value| !value.is_empty() && !value.to_str().is_some_and(off))
        })
}

#[cfg(unix)]
/// Total size kept, from `RAVUM_INCREMENTAL_MAX_MB` (default 2 GiB).
fn limit() -> u64 {
    std::env::var("RAVUM_INCREMENTAL_MAX_MB")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(2048)
        .saturating_mul(1024 * 1024)
}

#[cfg(unix)]
pub use unix::{acquire, clean, status, verdicts_dir, Slot};

/// Where test results are, without the checks: only to remove one.
#[cfg(unix)]
pub fn verdicts_path() -> Option<PathBuf> {
    location().map(|location| location.join("tests"))
}

#[cfg(unix)]
mod unix {
    use std::fs::{self, File, Metadata, OpenOptions, TryLockError};
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    use crate::util;

    /// One locked entry of the cache.
    pub struct Slot {
        /// The verified cache root, `<location>/incremental`.
        pub root: PathBuf,
        /// Stable directories of this entry: generated sources, `-o`, `-C incremental`.
        pub source: PathBuf,
        pub output: PathBuf,
        pub state: PathBuf,
        dir: PathBuf,
        /// Also given to `rustc`, so that the entry stays locked while a
        /// compiler outlives a killed `ravum-lang`.
        pub lock: File,
    }

    /// A directory only its owner can access, created if missing.
    fn private_dir(path: &Path, owner: u32) -> Result<(), String> {
        match fs::DirBuilder::new().mode(0o700).create(path) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                return Err(format!("cannot create `{}`: {error}", path.display()));
            }
            _ => {}
        }
        let meta = inspect(path)?;
        if !meta.is_dir() || meta.uid() != owner || meta.mode() & 0o077 != 0 {
            return Err(format!(
                "`{}` must be a directory of this user with mode 0700, not a link",
                path.display()
            ));
        }
        Ok(())
    }

    fn inspect(path: &Path) -> Result<Metadata, String> {
        fs::symlink_metadata(path)
            .map_err(|error| format!("cannot inspect `{}`: {error}", path.display()))
    }

    /// The user this process writes files as.
    fn current_user(dir: &Path) -> Result<u32, String> {
        let probe = dir.join(format!(".owner-{}", std::process::id()));
        let _ = fs::remove_file(&probe);
        let user = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&probe)
            .and_then(|file| file.metadata())
            .map(|meta| meta.uid());
        let _ = fs::remove_file(&probe);
        user.map_err(|error| format!("cannot write in `{}`: {error}", dir.display()))
    }

    /// Resolve `location`, create `<location>/incremental` and check that nobody
    /// else can write it or replace one of its parents, and that it is outside
    /// `project` (a package, or the directory of a single file) and every
    /// Ravum package.
    fn open_root(location: &Path, project: Option<&Path>) -> Result<(PathBuf, u32), String> {
        let existing = location
            .ancestors()
            .find(|path| path.exists())
            .ok_or_else(|| "no existing parent".to_string())?;
        let mut base = fs::canonicalize(existing)
            .map_err(|error| format!("cannot resolve `{}`: {error}", existing.display()))?;
        let missing = location.strip_prefix(existing).map_err(|e| e.to_string())?;
        for dir in base.ancestors().chain([location]) {
            if dir.join("ravum.toml").exists() || dir.file_name().is_some_and(|n| n == ".ravum") {
                return Err(format!("`{}` is inside a project", location.display()));
            }
        }
        if project.is_some_and(|project| base.join(missing).starts_with(project)) {
            return Err(format!("`{}` is inside the project", location.display()));
        }
        for component in missing.components() {
            let std::path::Component::Normal(name) = component else {
                return Err(format!("`{}` is not a plain path", location.display()));
            };
            base.push(name);
            match fs::DirBuilder::new().mode(0o700).create(&base) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                    return Err(format!("cannot create `{}`: {error}", base.display()));
                }
                _ => {}
            }
        }
        if !inspect(&base)?.is_dir() {
            return Err(format!("`{}` is not a directory", base.display()));
        }
        let user = current_user(&base)?;
        for dir in base.ancestors() {
            let meta = inspect(dir)?;
            let open = meta.mode() & 0o022 != 0 && meta.mode() & 0o1000 == 0;
            if !meta.is_dir() || (meta.uid() != user && meta.uid() != 0) || open {
                return Err(format!(
                    "`{}` is a link, belongs to another user or can be written by others",
                    dir.display()
                ));
            }
        }
        let root = base.join("incremental");
        private_dir(&root, user)?;
        private_dir(&root.join("locks"), user)?;
        Ok((root, user))
    }

    /// `Ok(None)`: another process holds it.
    fn try_lock(root: &Path, key: &str) -> Result<Option<File>, String> {
        let path = root.join("locks").join(key);
        // Never a regular file, even after an error: whoever holds its lock must
        // keep being seen.
        if fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
            remove(&path);
            return Err(format!("`{}` was not a regular file", path.display()));
        }
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .map_err(|error| format!("cannot open `{}`: {error}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => {
                Err(format!("cannot lock `{}`: {error}", path.display()))
            }
        }
    }

    /// Remove whatever is at `path`, even a tree left without write access,
    /// never following a link.
    fn remove(path: &Path) -> bool {
        let Ok(meta) = fs::symlink_metadata(path) else {
            return true;
        };
        if !meta.is_dir() {
            return fs::remove_file(path).is_ok();
        }
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove(&entry.path());
            }
        }
        fs::remove_dir_all(path).is_ok()
    }

    /// Lock the entry of `key` for the project at `project`. `None` builds
    /// without cache: entry busy (silent) or location refused (warned).
    pub fn acquire(project: &Path, key: &str) -> Option<Slot> {
        let project = fs::canonicalize(project).ok()?;
        let opened = super::location()
            .ok_or_else(|| "no absolute RAVUM_CACHE_DIR or HOME".to_string())
            .and_then(|location| open_root(&location, Some(&project)))
            .and_then(|(root, user)| {
                let Some(lock) = try_lock(&root, key)? else {
                    return Ok(None);
                };
                let dir = root.join(key);
                let slot = Slot {
                    source: dir.join("src"),
                    output: dir.join("out"),
                    state: dir.join("incr"),
                    root,
                    dir,
                    lock,
                };
                match slot.prepare(user) {
                    Ok(()) => Ok(Some(slot)),
                    Err(error) => {
                        // Removes the entry while it is still locked.
                        slot.discard();
                        Err(error)
                    }
                }
            });
        opened.unwrap_or_else(|reason| {
            util::diag(format_args!(
                "warning: incremental cache not used: {reason} (RAVUM_INCREMENTAL=0 disables it)\n"
            ));
            None
        })
    }

    /// `<location>/tests`, verified like the build cache; `None` (warned) if
    /// the location is refused.
    pub fn verdicts_dir(project: &Path) -> Option<PathBuf> {
        let project = fs::canonicalize(project).ok()?;
        super::location()
            .ok_or_else(|| "no absolute RAVUM_CACHE_DIR or HOME".to_string())
            .and_then(|location| open_root(&location, Some(&project)))
            .and_then(|(root, user)| {
                let dir = root.with_file_name("tests");
                private_dir(&dir, user).map(|()| dir)
            })
            .map_err(|reason| {
                util::diag(format_args!(
                    "warning: test cache not used: {reason} (RAVUM_TEST_CACHE=0 disables it)\n"
                ));
            })
            .ok()
    }

    /// Entry directories: name, last use, size.
    fn entries(root: &Path) -> Vec<(String, SystemTime, u64)> {
        let Ok(read) = fs::read_dir(root) else {
            return Vec::new();
        };
        read.filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let ours = name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit());
                if !ours || !entry.file_type().ok()?.is_dir() {
                    return None;
                }
                let used = fs::metadata(entry.path().join("used"))
                    .and_then(|meta| meta.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                // Recorded by the last build, so that the others are not walked.
                let size = fs::read_to_string(entry.path().join("used"))
                    .ok()
                    .and_then(|text| text.parse().ok())
                    .unwrap_or_else(|| size_of(&entry.path()));
                Some((name, used, size))
            })
            .collect()
    }

    fn size_of(dir: &Path) -> u64 {
        util::dir_stats(dir).map_or(0, |stats| stats.bytes)
    }

    impl Slot {
        fn prepare(&self, user: u32) -> Result<(), String> {
            private_dir(&self.dir, user)?;
            // Left by an interrupted build.
            remove(&self.output);
            for dir in [&self.source, &self.output, &self.state] {
                private_dir(dir, user)?;
            }
            Ok(())
        }

        /// Remove the entry: its content can no longer be trusted to build.
        pub fn discard(self) {
            remove(&self.dir);
        }

        /// Keep the cache under its size limit, least recently used first; an
        /// entry larger than the limit is not kept at all.
        pub fn finish(self) {
            let _ = fs::write(self.dir.join("used"), size_of(&self.dir).to_string());
            let mut entries = entries(&self.root);
            let mut total: u64 = entries.iter().map(|entry| entry.2).sum();
            let limit = super::limit();
            entries.sort_by_key(|entry| entry.1);
            for (name, _, size) in entries {
                if total <= limit {
                    break;
                }
                let dir = self.root.join(&name);
                // Our own entry is already locked; a busy one is left alone.
                let lock = try_lock(&self.root, &name).ok().flatten();
                if (dir == self.dir || lock.is_some()) && remove(&dir) {
                    total -= size;
                }
            }
        }
    }

    fn existing_root() -> Result<Option<PathBuf>, String> {
        let Some(location) = super::location() else {
            return Ok(None);
        };
        if !location.join("incremental").exists() {
            return Ok(None);
        }
        open_root(&location, None).map(|(root, _)| Some(root))
    }

    /// Location, number of entries and size.
    pub fn status() -> Result<String, String> {
        let Some(root) = existing_root()? else {
            return Ok("state: absent".to_string());
        };
        let entries = entries(&root);
        let verdicts = fs::read_dir(root.with_file_name("tests")).map_or(0, Iterator::count);
        Ok(format!(
            "test results: {verdicts} project(s)\ncache: {}\nsize: {} bytes ({} entries, limit {} bytes)",
            root.display(),
            entries.iter().map(|entry| entry.2).sum::<u64>(),
            entries.len(),
            super::limit()
        ))
    }

    /// Remove every entry that no build is using; nothing else is touched.
    pub fn clean() -> Result<String, String> {
        let Some(root) = existing_root()? else {
            return Ok("cache: nothing to clean".to_string());
        };
        let verdicts = root.with_file_name("tests");
        if verdicts.exists() && !remove(&verdicts) {
            return Err(format!("cannot remove `{}`", verdicts.display()));
        }
        let (mut removed, mut busy) = (0, 0);
        for (name, _, _) in entries(&root) {
            let lock = try_lock(&root, &name).ok().flatten();
            if lock.is_some() && remove(&root.join(&name)) {
                removed += 1;
            } else {
                busy += 1;
            }
        }
        Ok(format!(
            "removed {removed} incremental entries from {} ({busy} in use or not removable)",
            root.display()
        ))
    }
}

/// No verified access rights on this system: there is never a cache.
#[cfg(not(unix))]
pub struct Slot {
    pub root: PathBuf,
    pub source: PathBuf,
    pub output: PathBuf,
    pub state: PathBuf,
    pub lock: std::fs::File,
}

#[cfg(not(unix))]
impl Slot {
    pub fn discard(self) {}
    pub fn finish(self) {}
}

#[cfg(not(unix))]
pub fn acquire(_project: &Path, _key: &str) -> Option<Slot> {
    None
}

#[cfg(not(unix))]
pub fn verdicts_path() -> Option<PathBuf> {
    None
}

#[cfg(not(unix))]
pub fn verdicts_dir(_project: &Path) -> Option<PathBuf> {
    None
}

#[cfg(not(unix))]
pub fn status() -> Result<String, String> {
    Ok("state: not supported on this system".to_string())
}

#[cfg(not(unix))]
pub fn clean() -> Result<String, String> {
    status()
}
