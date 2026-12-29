//! One generated Rust file per Ravum module: same program, same guarantees as
//! the single file it is cut from.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;

struct Package(PathBuf);

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MAIN: &str = r#"use std::io;
mod geometry;
mod text;

mod case {
    pub fn name() -> &str { "lower" }
}
mod Case {
    pub fn name() -> &str { "upper" }
}

fn main() {
    io::println(case::name());
    io::println(Case::name());
    io::println(text::block());
    let p = geometry::shape::Point { x: 2, y: 3 };
    io::println(&geometry::shape::area(&p).to_string());
}

test fn area_is_a_product() {
    let p = geometry::shape::Point { x: 4, y: 5 };
    assert_eq(geometry::shape::area(&p), 20);
}
"#;
const OUTPUT: &str = "lower\nupper\n}\npub mod x {\n6\n";

impl Package {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("ravum-split-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src/geometry")).expect("create package");
        let package = Self(root);
        package.write(
            "ravum.toml",
            "[package]\nname = \"split\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        );
        package.write("src/main.rv", MAIN);
        package.write("src/geometry/mod.rv", "pub mod shape;\n");
        package.write(
            "src/geometry/shape.rv",
            "pub struct Point {\n    pub x: i32,\n    pub y: i32,\n}\n\n\
             pub fn area(p: &Point) -> i32 {\n    p.x * p.y\n}\n",
        );
        // Text that looks like the generated structure must not be cut.
        package.write(
            "src/text.rv",
            "pub fn block() -> &str {\n    \"}\\npub mod x {\"\n}\n",
        );
        package
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    fn write(&self, relative: &str, text: &str) {
        fs::write(self.path(relative), text).expect("write source");
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ravum-lang"));
        command
            .args(args)
            .current_dir(&self.0)
            .env_remove("RAVUM_INCREMENTAL");
        command
    }

    fn ravum(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("run ravum-lang")
    }

    /// Build and return the isolated directory of this build.
    fn build(&self, args: &[&str]) -> PathBuf {
        let output = self.ravum(&[&["build", "."], args].concat());
        assert!(output.status.success(), "{}", text(&output));
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|line| line.strip_prefix("isolated: ").map(PathBuf::from))
            .expect("isolated directory")
    }

    fn binary(&self) -> PathBuf {
        self.path(".ravum/bin")
            .join(format!("split{}", std::env::consts::EXE_SUFFIX))
    }

    fn stdout(&self) -> String {
        let output = Command::new(self.binary()).output().expect("run artifact");
        assert!(output.status.success(), "{}", text(&output));
        String::from_utf8_lossy(&output.stdout).into_owned()
    }
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn module_files(isolated: &Path) -> BTreeMap<String, String> {
    fs::read_dir(isolated.join("gen/rvm_root"))
        .expect("module directory")
        .map(|entry| {
            let path = entry.expect("entry").path();
            let name = path.file_name().expect("name").to_string_lossy();
            (name.into_owned(), fs::read_to_string(&path).expect("read"))
        })
        .collect()
}

#[test]
fn each_module_is_a_file_and_the_published_text_is_the_same_program() {
    let package = Package::new("layout");
    let isolated = package.build(&[]);
    assert_eq!(package.stdout(), OUTPUT);

    let files = module_files(&isolated);
    // geometry, geometry::shape, text, case, Case; no temporary file left.
    let names: Vec<_> = files.keys().map(String::as_str).collect();
    assert_eq!(names, ["m0.rs", "m1.rs", "m2.rs", "m3.rs", "m4.rs"]);
    let root = fs::read_to_string(isolated.join("gen/main.rs")).expect("crate root");
    assert!(!root.contains("fn area("), "the module body left the root");
    let all: String = files.values().cloned().collect();
    assert_eq!(all.matches("fn area(").count(), 1);

    // The documented file stays complete on its own, and runs the same.
    let published = package.path(".ravum/gen/main.rs");
    let single = fs::read_to_string(&published).expect("published Rust");
    assert!(single.contains("fn area(") && !single.contains("#[path"));
    let alone = package.path("alone.rs");
    fs::write(&alone, &single).expect("copy");
    let program = package.path(&format!("alone{}", std::env::consts::EXE_SUFFIX));
    let rustc = std::env::var("RAVUM_RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let compiled = Command::new(rustc)
        .args(["--edition", "2021", "-C", "overflow-checks=on", "-o"])
        .arg(&program)
        .arg(&alone)
        .output()
        .expect("run rustc");
    assert!(compiled.status.success(), "{}", text(&compiled));
    let output = Command::new(&program).output().expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), OUTPUT);
}

#[test]
fn release_and_test_builds_use_the_modules_too() {
    let package = Package::new("modes");
    package.build(&["--release"]);
    assert_eq!(package.stdout(), OUTPUT);
    let output = package.ravum(&["test", "."]);
    assert!(output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("1 passed"), "{}", text(&output));
}

#[test]
fn rebuilding_one_snapshot_gives_the_same_bytes() {
    let package = Package::new("repro");
    package.build(&[]);
    let first = fs::read(package.binary()).expect("artifact");
    fs::remove_dir_all(package.path(".ravum")).expect("clean");
    package.build(&[]);
    let second = fs::read(package.binary()).expect("artifact");
    // The MSVC linker stamps its output with the time.
    if cfg!(windows) {
        return;
    }
    let (first, second) = if cfg!(target_os = "macos") {
        (macho_sections(&first), macho_sections(&second))
    } else {
        (&first[..], &second[..])
    };
    assert!(first == second, "two builds of one snapshot differ");
}

/// Code and data of a thin 64-bit Mach-O file: what lies between its load
/// commands and `__LINKEDIT`.
///
/// The rest differs between two builds, with or without one file per module:
/// the debug map in `__LINKEDIT` names the object files of `out/<pid>-<n>/`,
/// and the UUID and the ad hoc signature are computed from the whole file.
fn macho_sections(bytes: &[u8]) -> &[u8] {
    const HEADER: usize = 32;
    const LC_SEGMENT_64: usize = 0x19;
    let word = |at: usize| {
        let field = bytes[at..at + 4].try_into().expect("four bytes");
        usize::try_from(u32::from_le_bytes(field)).expect("offset")
    };
    assert_eq!(word(0), 0xfeed_facf, "not a thin 64-bit Mach-O file");
    let end = HEADER + word(20);
    let mut command = HEADER;
    while command < end {
        let name = &bytes[command + 8..command + 24];
        if word(command) == LC_SEGMENT_64 && name.starts_with(b"__LINKEDIT\0") {
            let sections = &bytes[end..word(command + 40)];
            assert!(!sections.is_empty(), "no code before `__LINKEDIT`");
            return sections;
        }
        command += word(command + 4);
    }
    panic!("no `__LINKEDIT` segment");
}

#[test]
fn an_edited_or_removed_module_never_leaves_its_old_code() {
    let package = Package::new("edit");
    let before = package.build(&[]);
    package.write(
        "src/geometry/shape.rv",
        "pub struct Point {\n    pub x: i32,\n    pub y: i32,\n}\n\n\
         pub fn area(p: &Point) -> i32 {\n    p.x + p.y\n}\n",
    );
    let after = package.build(&[]);
    assert_ne!(before, after, "a module is part of the build identity");
    assert_eq!(package.stdout(), OUTPUT.replace('6', "5"));

    package.write(
        "src/main.rv",
        "use std::io;\nmod text;\nfn main() {\n    io::println(text::block());\n}\n",
    );
    let removed = package.build(&[]);
    assert_eq!(package.stdout(), "}\npub mod x {\n");
    assert_eq!(module_files(&removed).len(), 1);
}

/// `.ravum` is untrusted: whatever is already there is replaced or never read.
#[test]
fn planted_and_damaged_module_files_do_not_reach_the_program() {
    let package = Package::new("planted");
    let isolated = package.build(&[]);
    let directory = isolated.join("gen/rvm_root");
    let garbage = "compile_error!(\"planted\");\n";
    for entry in fs::read_dir(&directory).expect("modules") {
        fs::write(entry.expect("entry").path(), garbage).expect("damage");
    }
    for name in ["m0", "rvm_text"] {
        fs::create_dir_all(directory.join(name)).expect("directory");
        fs::write(directory.join(name).join("mod.rs"), garbage).expect("plant");
    }
    fs::write(directory.join("rvm_text.rs"), garbage).expect("plant");
    fs::write(directory.join("m99.rs"), garbage).expect("plant");
    assert_eq!(
        package.build(&[]),
        isolated,
        "same snapshot, same directory"
    );
    assert_eq!(package.stdout(), OUTPUT);
}

#[cfg(unix)]
#[test]
fn links_planted_for_the_module_files_are_not_followed() {
    use std::os::unix::fs::symlink;

    let package = Package::new("links");
    let isolated = package.build(&[]);
    let directory = isolated.join("gen/rvm_root");
    let victim = package.path("victim");
    fs::write(&victim, "untouched").expect("victim");
    fs::remove_file(directory.join("m0.rs")).expect("remove module");
    symlink(&victim, directory.join("m0.rs")).expect("link file");
    package.build(&[]);
    assert_eq!(fs::read_to_string(&victim).expect("victim"), "untouched");

    let published = fs::read(package.binary()).expect("artifact");
    let outside = package.path("outside");
    fs::create_dir(&outside).expect("outside");
    fs::remove_dir_all(&directory).expect("remove modules");
    symlink(&outside, &directory).expect("link directory");
    let output = package.ravum(&["build", "."]);
    assert!(!output.status.success(), "{}", text(&output));
    assert_eq!(fs::read_dir(&outside).expect("list").count(), 0);
    assert!(
        fs::read(package.binary()).expect("artifact kept") == published,
        "a refused build replaced the published artifact"
    );
}

#[test]
fn concurrent_builds_of_two_snapshots_do_not_mix_their_modules() {
    let package = Package::new("concurrent");
    let shape = fs::read_to_string(package.path("src/geometry/shape.rv")).expect("source");
    let first = package.command(&["build", "."]);
    let spawn =
        |mut command: Command| thread::spawn(move || command.output().expect("run ravum-lang"));
    let mut running = vec![spawn(first)];
    running.push(spawn(package.command(&["build", "."])));
    running.push(spawn(package.command(&["build", ".", "--release"])));
    for build in running {
        let output = build.join().expect("join");
        assert!(output.status.success(), "{}", text(&output));
    }
    assert_eq!(package.stdout(), OUTPUT);

    // Edited while a build may still be running: that build publishes its own
    // snapshot or is refused as stale; the next one is the new source.
    let running = spawn(package.command(&["build", "."]));
    package.write(
        "src/geometry/shape.rv",
        &shape.replace("p.x * p.y", "p.x - p.y"),
    );
    let output = running.join().expect("join");
    assert!(
        output.status.success() || text(&output).contains("stale build rejected"),
        "{}",
        text(&output)
    );
    let seen = package.stdout();
    assert!(
        seen == OUTPUT || seen == OUTPUT.replace('6', "-1"),
        "mixed sources: {seen}"
    );
    package.build(&[]);
    assert_eq!(package.stdout(), OUTPUT.replace('6', "-1"));
}
