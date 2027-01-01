//! A project's `rust-toolchain` file must not choose the daemon's compiler:
//! `rustc` does not start in the daemon's current directory.
#![cfg(unix)]

use ravum_daemon::config::{BuildContext, ToolchainInfo};
use ravum_daemon::revision::CancelToken;
use ravum_daemon::rustc_driver::{DriverOptions, RustcDriver};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

#[test]
fn rustc_starts_outside_the_current_directory() {
    let root = std::env::temp_dir().join(format!("ravum-daemon-cwd-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let fake = root.join("rustc");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho \"release: $(pwd)\"\necho \"$(pwd)\" >&2\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(ToolchainInfo::query(&fake).unwrap().release, "/");

    let context = BuildContext {
        edition: "2021".to_owned(),
        crate_name: "unit".to_owned(),
        crate_type: "lib".to_owned(),
        flags: Vec::new(),
    };
    let source: PathBuf = root.join("lib.rs");
    let out_dir = root.join("out");
    let incremental = root.join("incremental");
    let options = DriverOptions {
        unit_dir: &root,
        root_path: &source,
        out_dir: &out_dir,
        incremental_dir: &incremental,
        context: &context,
        poll_interval_ms: 2,
        timeout_ms: 60_000,
    };
    let output = RustcDriver::new(&fake)
        .run(&options, &CancelToken::new())
        .unwrap();
    assert_eq!(output.stderr.trim(), "/");
    let _ = std::fs::remove_dir_all(&root);
}
