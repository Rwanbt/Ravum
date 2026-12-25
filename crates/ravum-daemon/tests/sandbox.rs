//! The compiler sees neither the daemon's environment nor, on Linux, its files.
//!
//! The filesystem cases need Landlock. They fail on a Linux kernel without it
//! unless `RAVUM_ALLOW_NO_LANDLOCK=1` declares them NOT_RUN.

use ravum_daemon::{single_file_request, AnalysisReport, BuildContext, Daemon, DaemonConfig};
use std::path::{Path, PathBuf};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ravum-daemon-sandbox-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn open(work: &Path) -> Daemon {
    Daemon::open(DaemonConfig {
        work_dir: work.to_path_buf(),
        ..DaemonConfig::default()
    })
    .expect("daemon open")
}

fn analyze(daemon: &Daemon, source: &str) -> AnalysisReport {
    let request = single_file_request(1, "u", "src/lib.rs", source, BuildContext::default());
    daemon.analyze(&request).expect("analysis")
}

fn messages(report: &AnalysisReport) -> String {
    report
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Cargo sets `CARGO_MANIFEST_DIR` in this process: it stands for a secret.
#[test]
fn env_macro_reads_only_allow_listed_variables() {
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let work = temp_dir("env");
    let daemon = open(&work);
    let report = analyze(&daemon, "pub const S: &str = env!(\"CARGO_MANIFEST_DIR\");");
    assert!(!report.success, "the daemon's environment leaked");
    assert!(messages(&report).contains("CARGO_MANIFEST_DIR"));
    let report = analyze(&daemon, "pub const S: &str = env!(\"PATH\");");
    assert!(report.success, "{}", messages(&report));
    let _ = std::fs::remove_dir_all(&work);
}

#[cfg(target_os = "linux")]
fn sandboxed(daemon: &Daemon) -> bool {
    use std::io::Write;
    let status = daemon.sandbox_status();
    if status.filesystem != ravum_daemon::Enforcement::None {
        return true;
    }
    assert_eq!(
        std::env::var("RAVUM_ALLOW_NO_LANDLOCK").as_deref(),
        Ok("1"),
        "filesystem isolation unavailable: {}",
        status.detail
    );
    // Written directly so the test harness does not capture it.
    let _ = writeln!(
        std::io::stderr(),
        "NOT_RUN (no Landlock): {}",
        status.detail
    );
    false
}

#[cfg(target_os = "linux")]
#[test]
fn files_outside_the_unit_cannot_be_included() {
    let work = temp_dir("outside");
    let daemon = open(&work.join("work"));
    if !sandboxed(&daemon) {
        return;
    }
    let secret = work.join("secret.rs");
    std::fs::write(
        &secret,
        "pub const CANARY: u8 = 1; compile_error!(\"c4n4ry\");",
    )
    .unwrap();
    let path = secret.display();
    for source in [
        format!("pub const S: &str = include_str!(\"{path}\");"),
        format!("include!(\"{path}\");"),
        format!("#[path = \"{path}\"]\npub mod stolen;"),
        "pub const S: &str = include_str!(\"/proc/self/environ\");".to_owned(),
        "pub const S: &str = include_str!(\"/etc/passwd\");".to_owned(),
    ] {
        let report = analyze(&daemon, &source);
        let messages = messages(&report);
        assert!(!report.success, "{source} must be refused");
        assert!(
            messages.contains("Permission denied"),
            "{source}: {messages}"
        );
        assert!(!messages.contains("c4n4ry"), "{source} read the file");
    }
    let _ = std::fs::remove_dir_all(&work);
}

#[cfg(target_os = "linux")]
#[test]
fn legitimate_units_still_compile_when_sandboxed() {
    use ravum_daemon::ExternInput;
    let work = temp_dir("legit");
    let daemon = open(&work);
    if !sandboxed(&daemon) {
        return;
    }
    let mut request = single_file_request(
        1,
        "dep",
        "src/lib.rs",
        "mod inner;\npub use inner::twice;\npub const T: &str = include_str!(\"data.txt\");",
        BuildContext {
            crate_name: "dep".to_owned(),
            ..BuildContext::default()
        },
    );
    for (path, content) in [
        ("src/inner.rs", "pub fn twice(x: u8) -> u8 { x * 2 }"),
        ("src/data.txt", "data"),
    ] {
        request.files.push(ravum_daemon::SourceFile {
            path: path.to_owned(),
            content: content.to_owned(),
        });
    }
    let dependency = daemon.analyze(&request).expect("dependency");
    assert!(dependency.success, "{}", messages(&dependency));
    let interface = dependency.artifact_sha256.expect("interface");
    let externs = [ExternInput {
        name: "dep".to_owned(),
        crate_name: "dep".to_owned(),
        bytes: daemon.artifact(&interface).expect("artifact"),
        interface_id: interface,
    }];
    // `proc_macro` metadata comes from the sysroot.
    let source = "extern crate proc_macro;\n\
                  pub fn f(_: Option<proc_macro::TokenStream>) -> u8 { dep::twice(1) }";
    for revision in [2, 3] {
        let source = format!("{source}\npub const R: u8 = {revision};");
        let request =
            single_file_request(revision, "u", "src/lib.rs", source, BuildContext::default());
        let report = daemon
            .analyze_with_externs(&request, &externs)
            .expect("dependent");
        assert!(report.success, "{}", messages(&report));
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// A compiler wrapper that needs a file of its own cannot run restricted, which
/// exercises the unsandboxed path on any kernel.
#[cfg(unix)]
#[test]
fn an_unsandboxable_compiler_is_reported_and_refused_in_strict_mode() {
    use std::os::unix::fs::PermissionsExt;
    let work = temp_dir("strict");
    let needed = work.join("needed");
    std::fs::write(&needed, "").unwrap();
    let wrapper = work.join("wrapper");
    let script = format!(
        "#!/bin/sh\ncat '{}' || exit 1\nexec rustc \"$@\"\n",
        needed.display()
    );
    std::fs::write(&wrapper, script).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut config = DaemonConfig {
        rustc: wrapper,
        work_dir: work.join("work"),
        ..DaemonConfig::default()
    };
    let daemon = Daemon::open(config.clone()).expect("best effort opens");
    assert_eq!(
        daemon.sandbox_status().filesystem,
        ravum_daemon::Enforcement::None
    );
    assert!(daemon.sandbox_status().detail.starts_with("NOT sandboxed"));
    config.require_sandbox = true;
    let error = Daemon::open(config).err().expect("strict mode refuses");
    assert!(error.message.contains("sandbox is required"), "{error}");
    let _ = std::fs::remove_dir_all(&work);
}
