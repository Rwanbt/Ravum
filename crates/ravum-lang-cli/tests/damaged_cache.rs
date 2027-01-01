//! G5.2: a damaged `.ravum` cache (truncated or overwritten outputs, as left by a
//! killed compiler or a failing disk) never blocks or corrupts the next build,
//! and a damaged lockfile is refused without producing anything.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn ravum(args: &[&str], package: &Path) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(args)
        .arg(package)
        .output()
        .expect("run ravum-lang");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.success(), text)
}

fn files(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("read cache") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            files(&path, found);
        } else {
            found.push(path);
        }
    }
}

#[test]
fn damaged_outputs_are_rebuilt_and_a_damaged_lockfile_is_refused() {
    let root = std::env::temp_dir().join(format!("ravum-damaged-cache-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).expect("create package");
    fs::write(
        root.join("ravum.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .expect("manifest");
    fs::write(
        root.join("src/main.rv"),
        "use std::io;\nfn main() -> () effects(io) { io::println(\"ok\"); }\n",
    )
    .expect("source");
    let (built, text) = ravum(&["build"], &root);
    assert!(built, "{text}");
    let binary = root
        .join(".ravum/bin")
        .join(format!("p{}", std::env::consts::EXE_SUFFIX));

    for damage in [None, Some(&b"\0\xff{{{"[..])] {
        let mut outputs = Vec::new();
        files(&root.join(".ravum"), &mut outputs);
        for path in &outputs {
            let bytes = fs::read(path).expect("read output");
            let damaged = damage.unwrap_or(&bytes[..bytes.len() / 2]);
            fs::write(path, damaged).expect("damage output");
        }
        let (built, text) = ravum(&["build"], &root);
        assert!(built, "{text}");
        let run = Command::new(&binary)
            .output()
            .expect("run rebuilt artifact");
        assert_eq!(run.stdout, b"ok\n");
    }

    let published = fs::read(&binary).expect("published artifact");
    fs::write(root.join("ravum.lock"), "[[").expect("damage lockfile");
    let (built, text) = ravum(&["build"], &root);
    assert!(!built && text.contains("E-MOD-LOCK"), "{text}");
    assert_eq!(fs::read(&binary).expect("artifact kept"), published);
    let _ = fs::remove_dir_all(&root);
}
