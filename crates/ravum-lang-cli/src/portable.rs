//! Machine-independent free text for `--json` (DIAG-7.5): tool failures quote
//! paths of the package, the toolchain and the temporary directory.

use std::path::{Path, PathBuf};

use crate::util::strip_verbatim;

const SEPARATORS: [char; 2] = ['/', '\\'];

/// Rewrites every absolute path of `message`: one under the package `root`
/// becomes relative to it, any other one keeps only its file name (as
/// `util::target_display` does). A path outside the package, the home and the
/// temporary directory that holds a space is only cut up to the space.
pub fn message(message: &str, root: &Path) -> String {
    let private: Vec<String> = ["HOME", "USERPROFILE"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .chain([std::env::temp_dir()])
        .flat_map(|directory| spellings(&directory))
        .collect();
    rewrite(message, &spellings(root), &private)
}

/// Both absolute forms of a directory; none for a filesystem root.
fn spellings(directory: &Path) -> Vec<String> {
    let absolute = [
        std::path::absolute(directory).ok(),
        std::fs::canonicalize(directory).ok(),
    ];
    let mut forms: Vec<String> = absolute
        .into_iter()
        .flatten()
        .map(|path| strip_verbatim(&path))
        .filter(|path| path.parent().is_some())
        .map(|path| {
            let shown = path.display().to_string();
            shown.trim_end_matches(['/', '\\', '.']).to_string()
        })
        .collect();
    forms.dedup();
    variants(forms)
}

/// The other ways a tool quotes a directory. `lld` drops the leading `/` of
/// debug-info paths (unless the rest is too short, such as `tmp`, to be told
/// from a relative path); a Debug-formatted Windows path doubles every `\`.
fn variants(mut forms: Vec<String>) -> Vec<String> {
    let doubled: Vec<String> = forms
        .iter()
        .filter(|form| form.contains('\\'))
        .map(|form| form.replace('\\', r"\\"))
        .collect();
    let rootless: Vec<String> = forms
        .iter()
        .filter_map(|form| form.strip_prefix('/'))
        .filter(|form| form.contains('/'))
        .map(str::to_string)
        .collect();
    forms.extend(rootless);
    forms.extend(doubled);
    forms
}

fn rewrite(text: &str, roots: &[String], private: &[String]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (index, _) in text.char_indices() {
        if index < copied || !may_start_path(&text[..index]) {
            continue;
        }
        if let Some((length, stand_in)) = replacement(&text[index..], roots, private) {
            out.push_str(&text[copied..index]);
            out.push_str(stand_in);
            copied = index + length;
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// A path never starts inside a word, a relative path or a URL. `-L/dir` is a
/// linker flag glued to its directory.
fn may_start_path(before: &str) -> bool {
    ["-L", "-I", "-B"].iter().any(|flag| before.ends_with(flag))
        || before
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || "._-~/\\}>".contains(c)))
}

/// What ends a path quoted in a message, besides white space.
fn is_delimiter(c: char) -> bool {
    "\"'`:,;()[]<>\n\r\t".contains(c)
}

/// The text after a known directory shows it was the whole name, not the start
/// of a sibling such as `proj.bak` or `proj copy`.
fn ends_name(after: &str) -> bool {
    after.starts_with(SEPARATORS) || after.chars().next().is_none_or(is_delimiter)
}

/// The length of the path starting `rest` and what stands for it.
fn replacement<'a>(
    rest: &'a str,
    roots: &[String],
    private: &[String],
) -> Option<(usize, &'a str)> {
    let known = |directories: &[String]| {
        directories
            .iter()
            .find(|d| rest.strip_prefix(d.as_str()).is_some_and(ends_name))
            .map(String::len)
    };
    if let Some(length) = known(roots) {
        let after = &rest[length..];
        let inside = after.trim_start_matches(SEPARATORS);
        return Some(if inside.len() < after.len() {
            (rest.len() - inside.len(), "")
        } else {
            (length, ".")
        });
    }
    // A private directory may hold spaces: the path ends after it, not in it.
    let private = known(private);
    let skip = match private {
        Some(length) => length,
        None => absolute_prefix(rest)?,
    };
    let end = rest[skip..]
        .find(|c: char| c.is_whitespace() || is_delimiter(c))
        .map_or(rest.len(), |end| skip + end);
    let path = rest[..end].trim_end_matches(['/', '\\', '.']);
    if private == Some(path.len()) {
        return Some((path.len(), "_"));
    }
    // `/name` alone (or `/=`, `/2`) names nothing private.
    if rest.starts_with('/') && path.rfind('/') == Some(0) {
        return None;
    }
    Some((path.len(), path.rsplit(SEPARATORS).next().unwrap_or("")))
}

/// For an absolute path, the length of its start that may hold a `:`.
fn absolute_prefix(rest: &str) -> Option<usize> {
    let drive = |text: &str| {
        let bytes = text.as_bytes();
        bytes.len() > 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\')
    };
    if let Some(after) = rest.strip_prefix(r"\\?\") {
        Some(if drive(after) { 6 } else { 4 })
    } else if drive(rest) || rest.starts_with(r"\\") {
        Some(2)
    } else {
        let after = rest.strip_prefix('/')?;
        (!after.starts_with(['/', '*'])).then_some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Root `/srv/w/proj`, home `/home/u`, temporary directory `/var/tmp`.
    fn clean(text: &str) -> String {
        let forms = |dirs: &[&str]| variants(dirs.iter().map(|d| d.to_string()).collect());
        rewrite(
            text,
            &forms(&["/srv/w/proj"]),
            &forms(&["/home/u", "/var/tmp"]),
        )
    }

    fn check(cases: &[(&str, &str)]) {
        for (input, expected) in cases {
            assert_eq!(clean(input), *expected, "{input}");
        }
    }

    #[test]
    fn paths_under_the_package_become_relative() {
        check(&[
            (
                "cannot create `/srv/w/proj/.ravum/bin`",
                "cannot create `.ravum/bin`",
            ),
            ("in /srv/w/proj: no", "in .: no"),
            ("(srv/w/proj/gen/main.rs:7)", "(gen/main.rs:7)"),
        ]);
    }

    #[test]
    fn other_absolute_paths_keep_their_file_name() {
        check(&[
            ("cannot find `/opt/x/bin/rustc`", "cannot find `rustc`"),
            ("\"/usr/lib/a.o\" \"-L/usr/lib\"", "\"a.o\" \"-Llib\""),
            ("--> /a/b/main.rs:3:7", "--> main.rs:3:7"),
            ("native=/a/b,/c/d/", "native=b,d/"),
            ("(home/u/.cargo/x.rs:1)", "(x.rs:1)"),
            ("home is /home/u: no", "home is _: no"),
            (r"at C:\Users\me\x.rs:1", "at x.rs:1"),
            (r"at \\?\C:\Users\me\x.obj", "at x.obj"),
        ]);
    }

    #[test]
    fn relative_paths_are_not_cut() {
        check(&[
            ("src/tmp/x.rs", "src/tmp/x.rs"),
            ("src/home/u/x.rs", "src/home/u/x.rs"),
            (".ravum/var/tmp/a", ".ravum/var/tmp/a"),
        ]);
    }

    #[test]
    fn urls_are_untouched() {
        let url = "see https://h.io/srv/w/proj/x and https://h.io/home/u/y";
        check(&[(url, url)]);
    }

    #[test]
    fn a_sibling_of_the_package_is_not_the_package() {
        check(&[
            ("/srv/w/proj.bak/src/a.rs", "a.rs"),
            ("/srv/w/proj-lib/x.a", "x.a"),
            ("/srv/w/proj copy/a.rs", "proj copy/a.rs"),
        ]);
    }

    #[test]
    fn operators_and_comments_are_untouched() {
        let code = "a /= 2; /* c */ b / c // d\n\"quoted\" \\ back";
        check(&[(code, code)]);
    }

    /// `USERPROFILE=C:\Users\John Smith`, with `TEMP` below it.
    fn clean_windows(text: &str) -> String {
        let forms = |dir: &str| variants(vec![dir.to_string()]);
        let mut private = forms(r"C:\Users\John Smith");
        private.extend(forms(r"C:\Users\John Smith\AppData\Local\Temp"));
        rewrite(text, &forms(r"C:\Users\John Smith\proj"), &private)
    }

    #[test]
    fn debug_formatted_windows_paths_hide_the_user_name() {
        for (input, expected) in [
            (
                r#""C:\\Users\\John Smith\\proj\\.ravum\\x.exe""#,
                r#"".ravum\\x.exe""#,
            ),
            (
                r#""/OUT:C:\\Users\\John Smith\\proj\\.ravum\\x.exe""#,
                r#""/OUT:.ravum\\x.exe""#,
            ),
            (
                r#""C:\\Users\\John Smith\\AppData\\Local\\Temp\\rustcA\\symbols.o""#,
                r#""symbols.o""#,
            ),
            (r#""C:\\Users\\John Smith\\.cargo\\a.lib""#, r#""a.lib""#),
            (r#""C:\\Users\\John Smith""#, r#""_""#),
        ] {
            assert_eq!(clean_windows(input), expected, "{input}");
        }
    }

    #[test]
    fn plain_windows_paths_are_rewritten_as_before() {
        for (input, expected) in [
            (r"C:\Users\John Smith\proj\.ravum\x.exe", r".ravum\x.exe"),
            (r"/OUT:C:\Users\John Smith\proj\x.exe", "/OUT:x.exe"),
            (
                r"C:\Users\John Smith\AppData\Local\Temp\s\symbols.o",
                "symbols.o",
            ),
            (r"in C:\Users\John Smith\proj: no", "in .: no"),
        ] {
            assert_eq!(clean_windows(input), expected, "{input}");
        }
    }

    #[test]
    fn a_non_ascii_verbatim_drive_does_not_panic() {
        check(&[(r"\\?\€:", "€:"), (r"\\?\é", "é")]);
    }
}
