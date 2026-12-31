//! Per-user `rustc` incremental cache (H-9, DEC-1230-4).
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

/// A private directory holding a project and the user's cache directory.
struct Space(PathBuf);

impl Drop for Space {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("set mode");
}

impl Space {
    fn new(tag: &str) -> Self {
        // Not `TMPDIR`: the cache is refused below a directory others can write,
        // and `/tmp` is sticky.
        let root = Path::new("/tmp").join(format!("ravum-user-cache-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("project/src")).expect("create project");
        mode(&root, 0o700);
        let space = Self(root);
        space.write(
            "ravum.toml",
            "[package]\nname = \"cached\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        );
        space.write("src/main.rv", &main("one", ""));
        space
    }

    fn write(&self, relative: &str, text: &str) {
        fs::write(self.0.join("project").join(relative), text).expect("write source");
    }

    fn cache(&self) -> PathBuf {
        self.0.join("cache")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ravum-lang"));
        command
            .args(args)
            .current_dir(self.0.join("project"))
            .env("RAVUM_CACHE_DIR", self.cache())
            .env_remove("RAVUM_INCREMENTAL")
            .env_remove("RAVUM_INCREMENTAL_MAX_MB")
            .env_remove("RAVUM_RUSTC");
        for name in CI_VARIABLES {
            command.env_remove(name);
        }
        command
    }

    fn build(&self) -> Output {
        let output = self
            .command(&["build", "."])
            .output()
            .expect("run ravum-lang");
        assert!(output.status.success(), "{}", text(&output));
        output
    }

    fn published(&self, suffix: &str) -> String {
        fs::read_to_string(self.0.join(format!("project/.ravum/bin/cached{suffix}")))
            .expect("published file")
    }

    fn cached(&self) -> bool {
        self.published(".build.json")
            .contains("\"incremental\": true")
    }

    /// Exit code, stdout and stderr of the published program.
    fn program(&self) -> (Option<i32>, String) {
        let output = Command::new(self.0.join("project/.ravum/bin/cached"))
            .output()
            .expect("run artifact");
        (output.status.code(), text(&output))
    }

    /// The same sources built with no cache at all.
    fn fresh(&self) -> (Option<i32>, String) {
        let output = self
            .command(&["build", "."])
            .env("CI", "true")
            .output()
            .expect("run ravum-lang");
        assert!(output.status.success(), "{}", text(&output));
        assert!(!self.cached());
        self.program()
    }

    fn entries(&self) -> Vec<PathBuf> {
        let Ok(read) = fs::read_dir(self.cache().join("incremental")) else {
            return Vec::new();
        };
        read.filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.file_name().is_some_and(|name| name != "locks"))
            .collect()
    }
}

fn main(word: &str, more: &str) -> String {
    format!("use std::io;\n{more}\nfn main() {{\n    io::println(\"{word}\");\n}}\n")
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            files(&entry.path(), found);
        } else {
            found.push(entry.path());
        }
    }
}

#[test]
fn edits_give_the_same_program_as_a_fresh_build() {
    let space = Space::new("edits");
    let edits: [&[(&str, String)]; 5] = [
        &[("src/main.rv", main("one", ""))],
        &[("src/main.rv", main("two", ""))],
        &[
            ("src/extra.rv", "pub fn n() -> i32 { 7 }\n".to_string()),
            (
                "src/main.rv",
                "use std::io;\nmod extra;\nfn main() { io::println(&extra::n().to_string()); }\n"
                    .to_string(),
            ),
        ],
        &[(
            "src/main.rv",
            "fn main() {\n    let d = [0];\n    let x = 1 / d[0];\n    assert_eq(x, 0);\n}\n"
                .to_string(),
        )],
        &[("src/main.rv", main("one", ""))],
    ];
    for edit in edits {
        for (file, text) in edit {
            space.write(file, text);
        }
        space.build();
        assert!(space.cached(), "the cache was not used");
        let cached = space.program();
        assert!(space
            .published(".verdict.json")
            .contains("incremental cache"));
        assert_eq!(cached, space.fresh());
    }
    assert_eq!(space.entries().len(), 1, "one entry across edits");
    assert_eq!(
        fs::metadata(&space.entries()[0])
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    // A rejected edit keeps the last good program.
    space.build();
    space.write("src/main.rv", "fn main() { nothing(); }\n");
    let rejected = space.command(&["build", "."]).output().unwrap();
    assert!(!rejected.status.success());
    assert_eq!(space.program().1, "one\n");
}

#[test]
fn release_ci_and_the_switch_never_touch_the_cache() {
    let space = Space::new("off");
    let build: &[&str] = &["build", "."];
    let ci = CI_VARIABLES.map(|name| (name, "True", build));
    for (name, value, args) in ci.into_iter().chain([
        ("RAVUM_INCREMENTAL", "0", build),
        ("RAVUM_UNUSED", "", &["build", ".", "--release"]),
    ]) {
        let output = space.command(args).env(name, value).output().unwrap();
        assert!(output.status.success(), "{}", text(&output));
        assert!(!space.cache().exists(), "{name} {args:?}");
        assert!(!space.cached());
        assert!(!space.published(".verdict.json").contains("incremental"));
    }
}

/// The build succeeds, says why, and writes nothing in the refused place.
fn refused(space: &Space, cache: &Path) {
    let output = space
        .command(&["build", "."])
        .env("RAVUM_CACHE_DIR", cache)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("incremental cache not used"),
        "{}",
        text(&output)
    );
    assert!(!space.cached());
    let mut written = Vec::new();
    files(&cache.join("incremental"), &mut written);
    assert!(written.is_empty(), "{written:?}");
    assert_eq!(space.program().1, "one\n");
}

#[test]
fn doubtful_places_are_refused() {
    let space = Space::new("refused");
    let inside = space.0.join("project/.ravum/shipped");
    refused(&space, &inside);
    refused(&space, &space.0.join("project/cache"));

    let other = space.0.join("other-project");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("ravum.toml"), "").unwrap();
    refused(&space, &other.join("cache"));

    let open = space.0.join("open");
    fs::create_dir_all(open.join("incremental")).unwrap();
    mode(&open, 0o700);
    mode(&open.join("incremental"), 0o755);
    refused(&space, &open);

    let shared = space.0.join("shared");
    fs::create_dir(&shared).unwrap();
    mode(&shared, 0o777);
    refused(&space, &shared.join("cache"));

    let linked = space.0.join("linked");
    let target = space.0.join("target");
    fs::create_dir(&linked).unwrap();
    fs::create_dir(&target).unwrap();
    mode(&linked, 0o700);
    mode(&target, 0o700);
    symlink(&target, linked.join("incremental")).unwrap();
    refused(&space, &linked);
}

#[test]
fn a_damaged_object_does_not_break_the_build() {
    let space = Space::new("damaged");
    space.build();
    let mut found = Vec::new();
    files(&space.entries()[0].join("incr"), &mut found);
    let objects: Vec<_> = found
        .iter()
        .filter(|path| path.extension().is_some_and(|e| e == "o"))
        .collect();
    assert!(!objects.is_empty());
    for object in objects {
        fs::write(object, b"damaged").unwrap();
    }
    space.build();
    assert_eq!(space.program(), space.fresh());
}

#[test]
fn concurrent_builds_of_one_project_agree() {
    let space = Space::new("concurrent");
    space.build();
    space.write("src/main.rv", &main("two", ""));
    let children: Vec<_> = (0..4)
        .map(|_| {
            space
                .command(&["build", "."])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", text(&output));
        assert!(!text(&output).contains("warning"), "{}", text(&output));
    }
    assert_eq!(space.program().1, "two\n");
}

#[test]
fn the_size_limit_and_clean_remove_entries_only() {
    let space = Space::new("limit");
    let limited = space
        .command(&["build", "."])
        .env("RAVUM_INCREMENTAL_MAX_MB", "0")
        .output()
        .unwrap();
    assert!(limited.status.success(), "{}", text(&limited));
    assert!(space.entries().is_empty());

    space.build();
    let keep = space.cache().join("incremental/not-an-entry");
    fs::create_dir(&keep).unwrap();
    let status = space
        .command(&["cache", "status", "--user"])
        .output()
        .unwrap();
    assert!(text(&status).contains("1 entries"), "{}", text(&status));
    let clean = space
        .command(&["cache", "clean", "--user"])
        .output()
        .unwrap();
    assert!(text(&clean).contains("removed 1 "), "{}", text(&clean));
    assert_eq!(space.entries(), [keep]);
}

/// The entry is unusable: the build warns, drops it and still succeeds.
fn recovers(space: &Space, extra: &[(&str, &Path)]) {
    let output = space
        .command(&["build", "."])
        .envs(extra.iter().copied())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("warning:"), "{}", text(&output));
    assert!(!space.cached());
    assert!(space.entries().is_empty(), "{:?}", space.entries());
    assert_eq!(space.program().1, "two\n");
}

#[test]
fn a_cache_that_cannot_be_written_is_dropped() {
    type Damage = fn(&Path);
    let damages: [(&str, Damage); 4] = [
        ("root-is-a-directory", |entry| {
            fs::remove_file(entry.join("src/main.rs")).unwrap();
            fs::create_dir_all(entry.join("src/main.rs/x")).unwrap();
        }),
        ("sources-read-only", |entry| mode(&entry.join("src"), 0o500)),
        ("sources-are-a-file", |entry| {
            fs::remove_dir_all(entry.join("src")).unwrap();
            fs::write(entry.join("src"), "").unwrap();
        }),
        ("entry-is-a-file", |entry| {
            fs::remove_dir_all(entry).unwrap();
            fs::write(entry, "").unwrap();
        }),
    ];
    for (tag, damage) in damages {
        let space = Space::new(tag);
        space.build();
        damage(&space.entries()[0]);
        space.write("src/main.rv", &main("two", ""));
        recovers(&space, &[]);
        space.build();
        assert!(space.cached(), "{tag}");
        assert_eq!(space.program().1, "two\n", "{tag}");
    }
}

/// `rustc` only warns when it cannot use its directory: the build still works.
#[test]
fn a_read_only_state_directory_does_not_break_the_build() {
    let space = Space::new("state");
    space.build();
    let state = space.entries()[0].join("incr");
    mode(&state, 0o500);
    space.write("src/main.rv", &main("two", ""));
    space.build();
    mode(&state, 0o700); // so that the test can remove it
    assert_eq!(space.program().1, "two\n");
}

/// Stands for a full disk or a copy that fails: `rustc` fails, or produces no
/// file, only when it is given the cache.
#[test]
fn a_failure_of_the_cached_compilation_falls_back() {
    for (tag, then) in [("disk-full", "exit 1"), ("no-output", "exit 0")] {
        let space = Space::new(tag);
        let wrapper = space.0.join("rustc");
        let script =
            format!("#!/bin/sh\ncase \"$*\" in *incremental=*) {then};; esac\nexec rustc \"$@\"\n");
        fs::write(&wrapper, script).unwrap();
        mode(&wrapper, 0o700);
        space.write("src/main.rv", &main("two", ""));
        recovers(&space, &[("RAVUM_RUSTC", &wrapper)]);
    }
}

#[test]
fn the_directory_of_a_single_file_holds_no_cache() {
    let space = Space::new("single");
    let alone = space.0.join("alone");
    fs::create_dir(&alone).unwrap();
    fs::write(alone.join("one.rv"), main("one", "")).unwrap();
    let output = space
        .command(&["build", "one.rv"])
        .current_dir(&alone)
        .env("RAVUM_CACHE_DIR", alone.join("cache"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("inside the project"),
        "{}",
        text(&output)
    );
    assert!(!alone.join("cache/incremental").exists());
}
