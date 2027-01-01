//! A memory limit that one thread fits in must not be exceeded by parsing on
//! several: `check` used to abort under `ulimit -v` on a many-core machine.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[test]
fn check_succeeds_under_a_virtual_memory_limit() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("memory-limit-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("ravum.toml"),
        "[package]\nname = \"limited\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    // Enough source, in enough files, for the parser threads to start.
    let mut main = String::new();
    for m in 0..16 {
        let body: String = (0..100)
            .map(|i| format!("pub fn f{m}_{i}(x: i64) -> i64 {{\n    let y = x + 1;\n    y\n}}\n"))
            .collect();
        fs::write(root.join(format!("src/m{m}.rv")), body).unwrap();
        main.push_str(&format!("mod m{m};\n"));
    }
    main.push_str("fn main() {}\n");
    fs::write(root.join("src/main.rv"), main).unwrap();

    let out = Command::new("sh")
        .args(["-c", "ulimit -v 400000 && exec \"$0\" check \"$1\""])
        .arg(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{:?}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    fs::remove_dir_all(&root).unwrap();
}
