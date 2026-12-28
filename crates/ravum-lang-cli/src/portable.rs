//! Machine-independent free text for `--json` (DIAG-7.5): tool failures quote
//! paths of the package, the toolchain and the temporary directory.

use std::path::{Path, PathBuf};

use crate::util::strip_verbatim;

/// Rewrites every absolute path of `message`: one under the package `root`
/// becomes relative to it, any other one keeps only its file name (as
/// `util::target_display` does). A path outside those directories that holds a
/// space is only cut up to the space.
pub fn message(message: &str, root: &Path) -> String {
    let mut text = message.to_string();
    for root in &with_rootless(forms(root)) {
        text = text
            .replace(&format!("{root}/"), "")
            .replace(&format!("{root}\\"), "");
        text = replace_bare(&text, root);
    }
    // These may hold spaces: collapse them first so the scan sees one token.
    let private = ["HOME", "USERPROFILE"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .chain([std::env::temp_dir()]);
    for directory in private {
        for form in with_rootless(forms(&directory)) {
            let stand_in = if form.starts_with('/') { "/_" } else { "_" };
            text = text.replace(&form, stand_in);
        }
    }
    file_names(&text)
}

/// The package directory quoted on its own becomes `.`; a sibling that only
/// shares its prefix (`<root>-lib`) is left to the scan.
fn replace_bare(text: &str, root: &str) -> String {
    let mut parts = text.split(root);
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let sibling = part.starts_with(|c: char| c.is_alphanumeric() || "_-".contains(c));
        out.push_str(if sibling { root } else { "." });
        out.push_str(part);
    }
    out
}

/// The absolute spellings of a directory, longest first. Empty for a filesystem
/// root, which must not be replaced.
fn forms(directory: &Path) -> Vec<String> {
    let mut forms: Vec<String> = [
        std::path::absolute(directory).ok(),
        std::fs::canonicalize(directory).ok(),
    ]
    .into_iter()
    .flatten()
    .map(|path| strip_verbatim(&path))
    .filter(|path| path.parent().is_some())
    .map(|path| {
        path.display()
            .to_string()
            .trim_end_matches(['/', '\\', '.'])
            .to_string()
    })
    .collect();
    forms.sort_by_key(|form| std::cmp::Reverse(form.len()));
    forms.dedup();
    forms
}

/// `lld` quotes debug-info paths without their leading `/`: add those spellings,
/// unless one is too short (`tmp`) to be told from a relative path.
fn with_rootless(mut forms: Vec<String>) -> Vec<String> {
    let rootless: Vec<String> = forms
        .iter()
        .filter_map(|form| form.strip_prefix('/'))
        .filter(|form| form.contains('/'))
        .map(str::to_string)
        .collect();
    forms.extend(rootless);
    forms
}

fn file_names(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = absolute_start(&out, rest) {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        // Skip a verbatim prefix and a drive, whose `:` is not the end of the path.
        let verbatim = if tail.starts_with(r"\\?\") { 4 } else { 0 };
        let drive = if tail[verbatim..].chars().nth(1) == Some(':') {
            2
        } else {
            0
        };
        let skip = verbatim + drive;
        let end = tail[skip..]
            .find(|c: char| c.is_whitespace() || "\"'`:,;()[]<>".contains(c))
            .map_or(tail.len(), |end| end + skip);
        let path = tail[..end].trim_end_matches(['/', '\\', '.']);
        out.push_str(path.rsplit(['/', '\\']).next().unwrap_or(""));
        out.push_str(&tail[path.len()..end]);
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// Byte offset in `rest` of the next absolute path; `before` is the text that
/// precedes `rest`.
fn absolute_start(before: &str, rest: &str) -> Option<usize> {
    rest.char_indices().map(|(index, _)| index).find(|&index| {
        let mut previous = rest[..index].chars().rev().chain(before.chars().rev());
        let (last, second) = (previous.next(), previous.next());
        // `-L/dir`: a linker flag glued to its directory.
        let flag = second == Some('-') && matches!(last, Some('L' | 'I' | 'B'));
        let boundary =
            flag || last.is_none_or(|c| !(c.is_alphanumeric() || "._-~/\\}".contains(c)));
        let mut next = rest[index..].chars();
        let unix = next.clone().next() == Some('/')
            && next
                .clone()
                .nth(1)
                .is_some_and(|c| c != '/' && !c.is_whitespace());
        let first = next.next();
        let windows = (first.is_some_and(|c| c.is_ascii_alphabetic())
            && next.next() == Some(':')
            && matches!(next.next(), Some('\\' | '/')))
            || rest[index..].starts_with("\\\\");
        boundary && (unix || windows)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_paths_keep_their_file_name() {
        for (input, expected) in [
            ("cannot find `/opt/x/bin/rustc`", "cannot find `rustc`"),
            ("\"/usr/lib/a.o\" \"-L/usr/lib\"", "\"a.o\" \"-Llib\""),
            ("--> /a/b/main.rs:3:7", "--> main.rs:3:7"),
            ("native=/a/b,/c/d/", "native=b,d/"),
            (r"at C:\Users\me\x.rs:1", "at x.rs:1"),
            (r"at \\?\C:\Users\me\x.obj", "at x.obj"),
        ] {
            assert_eq!(file_names(input), expected, "{input}");
        }
    }

    #[test]
    fn other_text_is_untouched() {
        let text = "see https://doc.rust-lang.org/x, a / b, src/main.rv:1:2, \
                    \"quoted\" \\ back\nsecond // line";
        assert_eq!(file_names(text), text);
    }

    #[test]
    fn package_paths_become_relative_even_with_spaces() {
        let root = std::env::temp_dir().join("a package");
        let shown = strip_verbatim(&root).display().to_string();
        assert_eq!(
            message(&format!("cannot create `{shown}/.ravum/bin`"), &root),
            "cannot create `.ravum/bin`"
        );
        assert_eq!(message(&format!("in {shown}: no"), &root), "in .: no");
        let sibling = std::env::temp_dir().join("proj");
        let near = strip_verbatim(&sibling).display().to_string();
        assert_eq!(message(&format!("`{near}-lib/x.a`"), &sibling), "`x.a`");
        let rootless = shown.trim_start_matches('/');
        assert_eq!(
            message(&format!("({rootless}/gen/main.rs:7)"), &root),
            "(gen/main.rs:7)"
        );
    }
}
