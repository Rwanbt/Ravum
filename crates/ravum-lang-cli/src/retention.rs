//! Bounded `.ravum/build/` growth under `watch` (DEC-1227-4).
//!
//! A watch session removes its own old build directories and keeps the last
//! [`KEEP`]. A directory is removed only if this process created it and every
//! output directory in it is this process's: one another process built into is
//! left alone. Builds hold `.ravum/build.lock` shared, removal needs it
//! exclusive, so nothing is removed while another build is running.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

pub const KEEP: usize = 5;

/// Build directories this process created, least recently used first.
static SESSION: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn session() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    SESSION.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `None` when the lock file cannot be used; a symbolic link is never followed.
fn lock_file(cache: &Path) -> Option<File> {
    let path = cache.join("build.lock");
    if fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .ok()
}

/// Held by a build while it uses its build directory.
pub fn build_lock(cache: &Path) -> Option<File> {
    let file = lock_file(cache)?;
    file.lock_shared().ok()?;
    Some(file)
}

/// Record that a build used `dir`, which it `created` or found there.
pub fn used(dir: &Path, created: bool) {
    record(&mut session(), dir, created);
}

fn record(dirs: &mut Vec<PathBuf>, dir: &Path, created: bool) {
    let known = dirs.iter().position(|known| known == dir);
    if let Some(index) = known {
        dirs.remove(index);
    }
    if created || known.is_some() {
        dirs.push(dir.to_path_buf());
    }
}

/// Remove this session's old build directories, except the `protected` ones
/// (running and rollback versions). Best effort: retried after the next build.
pub fn prune(root: &Path, protected: &[&Path]) {
    let mut dirs = session();
    // Nothing to remove: do not create `.ravum/` for it.
    if dirs.len() <= KEEP {
        return;
    }
    if let Ok(cache) = crate::util::ensure_cache_dir(root) {
        prune_dirs(&cache, &mut dirs, protected);
    }
}

fn prune_dirs(cache: &Path, dirs: &mut Vec<PathBuf>, protected: &[&Path]) {
    let build = cache.join("build");
    if dirs.len() <= KEEP || !is_real_dir(&build) {
        return;
    }
    let Some(lock) = lock_file(cache) else {
        return;
    };
    if lock.try_lock().is_err() {
        return;
    }
    let old = dirs.len() - KEEP;
    let mut index = 0;
    dirs.retain(|dir| {
        let candidate = index < old;
        index += 1;
        if !candidate || protected.contains(&dir.as_path()) {
            return true;
        }
        // Forget, without removing, anything that is no longer only ours.
        if dir.parent() != Some(build.as_path()) || !only_ours(dir) {
            return false;
        }
        // `remove_dir_all` removes links, it does not follow them.
        fs::remove_dir_all(dir).is_err()
    });
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// Each build leaves `out/<pid>-<n>/`.
fn only_ours(dir: &Path) -> bool {
    let out = dir.join("out");
    if !is_real_dir(dir) || !is_real_dir(&out) {
        return false;
    }
    let ours = format!("{}-", std::process::id());
    fs::read_dir(out).is_ok_and(|mut entries| {
        entries.all(|entry| {
            entry.is_ok_and(|entry| entry.file_name().to_string_lossy().starts_with(&ours))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Cache(PathBuf);

    impl Cache {
        fn new(tag: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("ravum-retention-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("build")).unwrap();
            Self(path)
        }

        fn build(&self, name: &str, pid: u32) -> PathBuf {
            let dir = self.0.join("build").join(name);
            fs::create_dir_all(dir.join("out").join(format!("{pid}-0"))).unwrap();
            dir
        }

        fn session(&self, count: usize) -> Vec<PathBuf> {
            (0..count)
                .map(|n| self.build(&format!("s{n}"), std::process::id()))
                .collect()
        }
    }

    impl Drop for Cache {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn keeps_the_last_five_and_the_protected_ones() {
        let cache = Cache::new("last");
        let all = cache.session(9);
        let foreign = cache.build("foreign", 0);
        let mut dirs = all.clone();
        prune_dirs(&cache.0, &mut dirs, &[&all[1]]);
        let left: Vec<bool> = all.iter().map(|dir| dir.exists()).collect();
        assert_eq!(
            left,
            [false, true, false, false, true, true, true, true, true]
        );
        assert_eq!(dirs.len(), 6);
        assert!(foreign.exists());
    }

    #[test]
    fn only_created_directories_are_tracked_and_reuse_refreshes_them() {
        let mut dirs = Vec::new();
        record(&mut dirs, Path::new("a"), true);
        record(&mut dirs, Path::new("b"), true);
        record(&mut dirs, Path::new("found"), false);
        record(&mut dirs, Path::new("a"), false);
        assert_eq!(dirs, [PathBuf::from("b"), PathBuf::from("a")]);
    }

    #[test]
    fn a_directory_another_process_built_into_is_left_alone() {
        let cache = Cache::new("shared");
        let mut dirs = cache.session(7);
        let shared = dirs[0].clone();
        fs::create_dir(shared.join("out").join("0-0")).unwrap();
        prune_dirs(&cache.0, &mut dirs, &[]);
        assert!(shared.exists() && !dirs.contains(&shared));
        assert_eq!(dirs.len(), KEEP);
    }

    #[test]
    fn nothing_is_removed_while_a_build_is_running() {
        let cache = Cache::new("locked");
        let mut dirs = cache.session(7);
        let lock = build_lock(&cache.0).unwrap();
        prune_dirs(&cache.0, &mut dirs, &[]);
        assert_eq!(dirs.len(), 7);
        assert!(dirs[0].exists());
        drop(lock);
        prune_dirs(&cache.0, &mut dirs, &[]);
        assert_eq!(dirs.len(), KEEP);
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_never_followed() {
        use std::os::unix::fs::symlink;
        let cache = Cache::new("links");
        let outside = Cache::new("links-outside");
        let target = outside.build("victim", std::process::id());
        let mut dirs = cache.session(8);
        // A build directory, then its `out`, replaced by a link.
        fs::remove_dir_all(&dirs[0]).unwrap();
        symlink(&target, &dirs[0]).unwrap();
        fs::remove_dir_all(dirs[1].join("out")).unwrap();
        symlink(target.join("out"), dirs[1].join("out")).unwrap();
        // A link inside a removed directory.
        symlink(&target, dirs[2].join("gen")).unwrap();
        let [link, linked_out, inner] = [0, 1, 2].map(|n| dirs[n].clone());
        prune_dirs(&cache.0, &mut dirs, &[]);
        assert!(fs::symlink_metadata(&link).is_ok() && linked_out.exists());
        assert!(!inner.exists());
        assert!(target.join("out").is_dir());
        // A linked lock file or `build` directory stops everything.
        let mut dirs = vec![cache.build("x", std::process::id()); 7];
        fs::remove_file(cache.0.join("build.lock")).unwrap();
        symlink(outside.0.join("lock"), cache.0.join("build.lock")).unwrap();
        prune_dirs(&cache.0, &mut dirs, &[]);
        assert!(!outside.0.join("lock").exists() && dirs[0].exists());
    }
}
