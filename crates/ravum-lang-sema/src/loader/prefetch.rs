//! Parallel parsing of the files of a crate, ahead of the sequential load.
//!
//! The loader stays sequential: it alone assigns file ids, orders diagnostics
//! and applies limits. Before it walks a crate, this pass *guesses* the files
//! and ids it will meet and parses them on a few threads. A guess is used only
//! when the loader asks for exactly that id and that text; `parse_file` is a
//! pure function of the two, so a wrong or missing guess only means that the
//! file is parsed by the loader, as before. Nothing here reports anything.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Upper bound on parser threads.
const MAX_WORKERS: usize = 8;
/// Below this much source, threads cost more than they save.
const MIN_BYTES: usize = 64 * 1024;
/// Same stack as the thread the CLI runs on: `MAX_DEPTH` nested levels must fit.
const STACK_BYTES: usize = 64 * 1024 * 1024;

#[cfg(test)]
thread_local! {
    pub(super) static TEST_WORKERS: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

fn workers() -> usize {
    #[cfg(test)]
    if let Some(workers) = TEST_WORKERS.with(std::cell::Cell::get) {
        return workers;
    }
    std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_WORKERS))
}

fn min_bytes() -> usize {
    #[cfg(test)]
    if TEST_WORKERS.with(std::cell::Cell::get).is_some() {
        return 0;
    }
    MIN_BYTES
}

/// Fill `ctx.parse_cache` with the files reachable from `root` (canonical).
pub(super) fn prefetch(ctx: &mut CrateCtx<'_>, root: &Path) {
    let workers = workers();
    if workers < 2 {
        return;
    }
    let jobs = predict(ctx, root);
    let bytes: usize = jobs.iter().map(|(_, text)| text.len()).sum();
    if jobs.len() < 2 || bytes < min_bytes() {
        return;
    }
    let started = Instant::now();
    let next = AtomicUsize::new(0);
    let parse = || {
        let mut done = Vec::new();
        while let Some((id, text)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
            done.push((*id, parse_file(*id, text)));
        }
        done
    };
    let parsed: Vec<_> = std::thread::scope(|scope| {
        // A thread that cannot start, or panics, leaves its files to the loader.
        let handles: Vec<_> = (0..workers.min(jobs.len()))
            .map_while(|_| {
                std::thread::Builder::new()
                    .stack_size(STACK_BYTES)
                    .spawn_scoped(scope, parse)
                    .ok()
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .flatten()
            .collect()
    });
    let mut texts: BTreeMap<FileId, String> = jobs.into_iter().collect();
    for (id, result) in parsed {
        if let Some(text) = texts.remove(&id) {
            let diags = result.diags.into_vec();
            ctx.parse_cache
                .prefetched
                .insert(id, (text, result.program, diags));
        }
    }
    *ctx.parse_time += started.elapsed();
}

/// The `(id, text)` pairs the loader is expected to ask for, in its order
/// (preorder of the `mod` declarations), without the ones already cached.
fn predict(ctx: &CrateCtx<'_>, root: &Path) -> Vec<(FileId, String)> {
    let mut jobs = Vec::new();
    let mut seen = BTreeSet::new();
    let mut next = *ctx.next_file_id;
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        if seen.len() >= MAX_PACKAGE_FILES || !seen.insert(path.clone()) {
            continue;
        }
        let Some(text) = ctx
            .overrides
            .get(&path)
            .cloned()
            .or_else(|| read_quietly(&path))
        else {
            continue;
        };
        let id = ctx.file_ids.get(&path).copied().unwrap_or_else(|| {
            let id = next;
            next = next.saturating_add(1);
            id
        });
        if let Some(dir) = path.parent() {
            let children: Vec<PathBuf> = declared_modules(&text)
                .into_iter()
                .filter_map(|name| {
                    [
                        dir.join(format!("{name}.rv")),
                        dir.join(name).join("mod.rv"),
                    ]
                    .into_iter()
                    .find_map(|candidate| fs::canonicalize(candidate).ok())
                    .filter(|canonical| path_is_under(canonical, &ctx.src_root))
                })
                .collect();
            pending.extend(children.into_iter().rev());
        }
        if !ctx.parse_cache.holds(id, &text) {
            jobs.push((id, text));
        }
    }
    jobs
}

/// The text of a regular file within the size limit; links are not followed.
fn read_quietly(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_SIZE {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// Names of the `mod name;` declarations of `text`, outside comments and
/// literals. Approximate on purpose: see the module documentation.
pub(super) fn declared_modules(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let skip_space = |mut i: usize| {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        i
    };
    let mut names = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i < bytes.len() && !bytes[i..].starts_with(b"*/") {
                    i += 1;
                }
                i += 2;
            }
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote && bytes[i] != b'\n' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b if ident(b) => {
                let start = i;
                while bytes.get(i).is_some_and(|b| ident(*b)) {
                    i += 1;
                }
                if &bytes[start..i] != b"mod" {
                    continue;
                }
                let name = skip_space(i);
                let mut end = name;
                while bytes.get(end).is_some_and(|b| ident(*b)) {
                    end += 1;
                }
                if end > name && bytes.get(skip_space(end)) == Some(&b';') {
                    names.push(&text[name..end]);
                }
            }
            _ => i += 1,
        }
    }
    names
}
