// Writes that do not lose data (STD-3.8..3.20). Shared by the generated
// prelude (`include_str!`) and the development engines (`include!`), so the
// three engines run the same code and print the same messages.

/// The directory that holds `path` (`.` for a bare name).
fn rv_parent(path: &std::path::Path) -> &std::path::Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => std::path::Path::new("."),
    }
}

/// A directory to synchronise, opened before the change so that a directory
/// that cannot be synchronised fails while nothing has changed yet.
#[cfg(unix)]
fn rv_open_dir(path: &std::path::Path) -> std::io::Result<Option<std::fs::File>> {
    std::fs::File::open(rv_parent(path)).map(Some)
}

/// Only Unix can synchronise a directory through `std` (STD-3.18).
#[cfg(not(unix))]
fn rv_open_dir(_path: &std::path::Path) -> std::io::Result<Option<std::fs::File>> {
    Ok(None)
}

fn rv_sync_dir(dir: Option<std::fs::File>) -> std::io::Result<()> {
    match dir {
        Some(dir) => dir.sync_all(),
        None => Ok(()),
    }
}

/// The file a write goes to (a symbolic link is followed, STD-3.11) and the
/// metadata of the file already there.
fn rv_write_target(path: &str) -> std::io::Result<(std::path::PathBuf, Option<std::fs::Metadata>)> {
    use std::io::{Error, ErrorKind};
    if path.ends_with(std::path::is_separator) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "path ends with a separator",
        ));
    }
    let mut target = std::path::PathBuf::from(path);
    match std::fs::symlink_metadata(&target) {
        Ok(found) => {
            if found.file_type().is_symlink() {
                target = std::fs::canonicalize(&target)?;
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok((target, None)),
        Err(error) => return Err(error),
    }
    let found = std::fs::metadata(&target)?;
    if !found.is_file() {
        return Err(Error::new(ErrorKind::InvalidInput, "not a regular file"));
    }
    if found.permissions().readonly() {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "the file is read-only",
        ));
    }
    Ok((target, Some(found)))
}

/// The mode of the file that replaces one of mode `mode` (STD-3.12): never
/// more access than before. Set-id bits are dropped. The group keeps only the
/// rights others also had: `std` cannot see an access control list, and on a
/// file that has one the group bits are its mask, not the rights of the group.
/// When the group could not be kept, its members now count as others, which
/// get no more than the group had.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn rv_kept_mode(mode: u32, same_group: bool) -> u32 {
    let shared = mode & (mode >> 3) & 0o007;
    let others = if same_group { mode & 0o007 } else { shared };
    (mode & 0o700) | (shared << 3) | others
}

/// Gives the temporary file the group and the mode it replaces the file with.
#[cfg(unix)]
fn rv_keep_access(file: &std::fs::File, found: &std::fs::Metadata) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let same_group = file.metadata()?.gid() == found.gid()
        || std::os::unix::fs::fchown(file, None, Some(found.gid())).is_ok();
    let mode = rv_kept_mode(found.mode(), same_group);
    file.set_permissions(std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn rv_keep_access(file: &std::fs::File, found: &std::fs::Metadata) -> std::io::Result<()> {
    file.set_permissions(found.permissions())
}

/// A new file next to `target`, private until it takes the target's
/// permissions.
fn rv_new_temp(
    target: &std::path::Path,
    private: bool,
) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    // WebAssembly has no process identifier: asking for one panics.
    #[cfg(target_family = "wasm")]
    let process = 0u32;
    #[cfg(not(target_family = "wasm"))]
    let process = std::process::id();
    loop {
        let name = format!(
            ".rvtmp-{}-{}",
            process,
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let temp = rv_parent(target).join(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        match options.open(&temp) {
            Ok(file) => return Ok((temp, file)),
            // Left by an earlier process of the same identifier.
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

fn rv_replace_file(path: &str, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    let (target, existing) = rv_write_target(path)?;
    let dir = rv_open_dir(&target)?;
    let (temp, mut file) = rv_new_temp(&target, existing.is_some())?;
    let written = file.write_all(contents.as_bytes()).and_then(|()| {
        if let Some(found) = &existing {
            rv_keep_access(&file, found)?;
        }
        // `F_FULLFSYNC` on Apple systems, `FlushFileBuffers` on Windows.
        file.sync_all()
    });
    drop(file);
    if let Err(error) = written.and_then(|()| std::fs::rename(&temp, &target)) {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    rv_sync_dir(dir)
}

fn rv_append_file(path: &str, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    let (target, _) = rv_write_target(path)?;
    let dir = rv_open_dir(&target)?;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&target)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    rv_sync_dir(dir)
}

pub fn rv_durable_write_atomic(path: &str, contents: &str) -> Result<(), String> {
    rv_replace_file(path, contents).map_err(|error| format!("cannot write file `{path}`: {error}"))
}

pub fn rv_durable_append_string(path: &str, contents: &str) -> Result<(), String> {
    rv_append_file(path, contents)
        .map_err(|error| format!("cannot append to file `{path}`: {error}"))
}

pub fn rv_durable_rename(from: &str, to: &str) -> Result<(), String> {
    let run = || -> std::io::Result<()> {
        let source = rv_open_dir(std::path::Path::new(from))?;
        let destination = rv_open_dir(std::path::Path::new(to))?;
        std::fs::rename(from, to)?;
        // The new name first: a power cut between the two may leave both
        // names, never neither.
        rv_sync_dir(destination)?;
        rv_sync_dir(source)
    };
    run().map_err(|error| format!("cannot rename `{from}` to `{to}`: {error}"))
}

pub fn rv_durable_remove_file(path: &str) -> Result<(), String> {
    let run = || -> std::io::Result<()> {
        let dir = rv_open_dir(std::path::Path::new(path))?;
        std::fs::remove_file(path)?;
        rv_sync_dir(dir)
    };
    run().map_err(|error| format!("cannot remove file `{path}`: {error}"))
}

pub fn rv_durable_create_dir(path: &str) -> Result<(), String> {
    let run = || -> std::io::Result<()> {
        let dir = rv_open_dir(std::path::Path::new(path))?;
        std::fs::create_dir(path)?;
        rv_sync_dir(dir)
    };
    run().map_err(|error| format!("cannot create directory `{path}`: {error}"))
}
