//! UI-D30 (decisions D1a/D1c of 2026-12-06): `std::env`, `std::fs` and
//! `std::io::read_line` lower to typed host operations of the standard table
//! (`ravum-std-host-6`). The interpreter with the real `StdHost` prints the
//! same bytes as `ravum-lang run` (rustc): arguments, environment, file
//! written then read back, `Err` messages of a missing file and a missing
//! variable — and so does the JIT with the same host (lot c).

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, run_with_output, RunOutcome, StdHost, DEFAULT_STEPS};

const SOURCE: &str = r#"use std::io;
use std::env;
use std::fs;
fn main() -> () effects(io, fs, alloc) {
    let args = env::args();
    io::println(&args.len().to_string());
    let mut i: usize = 1;
    while i < args.len() {
        io::println(args[i].as_str());
        i = i + 1;
    }
    let dir = args[1].clone();
    match env::var("RV_HOST_PROBE") {
        Ok(v) => io::println(v.as_str()),
        Err(e) => io::println(e.message.as_str()),
    }
    match env::var("RV_HOST_PROBE_ABSENT_9F3") {
        Ok(v) => io::println(v.as_str()),
        Err(e) => io::println(e.message.as_str()),
    }
    let mut path = dir.clone();
    path.push_str("/out.txt");
    io::println(&fs::exists(path.as_str()).to_string());
    match fs::write_string(path.as_str(), "é😀\nline2") {
        Ok(_) => io::println("written"),
        Err(e) => io::println(e.message.as_str()),
    }
    io::println(&fs::exists(path.as_str()).to_string());
    match fs::read_to_string(path.as_str()) {
        Ok(t) => io::println(t.as_str()),
        Err(e) => io::println(e.message.as_str()),
    }
    let mut missing = dir.clone();
    missing.push_str("/missing.txt");
    match fs::read_to_string(missing.as_str()) {
        Ok(t) => io::println(t.as_str()),
        Err(e) => io::println(e.message.as_str()),
    }
    let mut bad = dir;
    bad.push_str("/no/such/dir/x.txt");
    match fs::write_string(bad.as_str(), "x") {
        Ok(_) => io::println("written"),
        Err(e) => io::println(e.message.as_str()),
    }
}
"#;

fn package(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rv-std-host-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"stdhost\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), SOURCE).unwrap();
    dir
}

#[test]
fn std_host_calls_print_the_same_bytes_on_rustc_and_the_interpreter() {
    let pkg = package("pkg");
    let work_rustc = pkg.join("work-rustc");
    let work_ir = pkg.join("work-ir");
    let work_jit = pkg.join("work-jit");
    std::fs::create_dir_all(&work_jit).unwrap();
    std::fs::create_dir_all(&work_rustc).unwrap();
    std::fs::create_dir_all(&work_ir).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&pkg)
        .arg("--")
        .arg(&work_rustc)
        .arg("second arg")
        .env("RV_HOST_PROBE", "valeur é")
        .env_remove("RV_HOST_PROBE_ABSENT_9F3")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "rustc path failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let reference = String::from_utf8(out.stdout)
        .unwrap()
        .replace(work_rustc.to_str().unwrap(), "<WORK>");

    let ir = compile_source(SOURCE).unwrap();
    assert_eq!(
        ir.host.as_ref().map(|t| t.version.as_str()),
        Some("ravum-std-host-6")
    );
    // The test process's environment is the host's (`env::var`).
    std::env::set_var("RV_HOST_PROBE", "valeur é");
    std::env::remove_var("RV_HOST_PROBE_ABSENT_9F3");
    let mut host = StdHost::new(vec![
        "stdhost".into(),
        work_ir.to_str().unwrap().into(),
        "second arg".into(),
    ]);
    let (r, output) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host);
    assert_eq!(r.render(), "value () ()", "{}", output.stderr);
    let ours = output.stdout.replace(work_ir.to_str().unwrap(), "<WORK>");
    assert_eq!(ours, reference);
    // The expected shape, so that agreement is not agreement on nothing.
    assert!(ours.starts_with("3\n<WORK>\nsecond arg\nvaleur é\ncannot read environment variable `RV_HOST_PROBE_ABSENT_9F3`: "), "{ours}");
    assert!(
        ours.contains("false\nwritten\ntrue\né😀\nline2\ncannot read file `<WORK>/missing.txt`: "),
        "{ours}"
    );
    assert!(
        ours.contains("cannot write file `<WORK>/no/such/dir/x.txt`: "),
        "{ours}"
    );
    assert_eq!(
        std::fs::read_to_string(work_ir.join("out.txt")).unwrap(),
        "é😀\nline2"
    );
    // Third engine: the JIT with the same standard host.
    let mut host = StdHost::new(vec![
        "stdhost".into(),
        work_jit.to_str().unwrap().into(),
        "second arg".into(),
    ]);
    let compiled = ravum_lang_jit::compile(&ir).unwrap();
    let (rj, jout) = compiled.run_with_host("main", ravum_lang_jit::DEFAULT_FUEL, &mut host);
    assert_eq!(rj.render(), "value () ()", "{}", jout.stderr);
    assert_eq!(
        jout.stdout.replace(work_jit.to_str().unwrap(), "<WORK>"),
        reference,
        "JIT"
    );
    assert_eq!(
        std::fs::read_to_string(work_jit.join("out.txt")).unwrap(),
        "é😀\nline2"
    );
    let _ = std::fs::remove_dir_all(&pkg);
}

#[test]
fn a_std_host_module_never_runs_without_its_host_on_any_engine() {
    let ir = compile_source(SOURCE).unwrap();
    let (r, out) = run_with_output(&ir, "main", DEFAULT_STEPS);
    assert!(
        matches!(&r, RunOutcome::Fault(s) if s.contains("no host")),
        "{}",
        r.render()
    );
    assert_eq!(out.stdout, "");
    let (r, out) = ravum_lang_jit::compile(&ir)
        .unwrap()
        .run_with_output("main", ravum_lang_jit::DEFAULT_FUEL);
    assert!(
        matches!(&r, RunOutcome::Fault(s) if s.contains("no host")),
        "{}",
        r.render()
    );
    assert_eq!(out.stdout, "");
}

#[test]
fn an_infallible_host_call_that_fails_stops_the_run_never_invents_a_value() {
    // `env::args` cannot fail in Ravum; a host that fails it stops the run
    // with the host's message (fail-closed).
    use ravum_lang_ir::interp::{Host, HostVal};
    struct Broken(ravum_lang_ir::ir::HostTable);
    impl Host for Broken {
        fn retained_words(&self, _root: &mut dyn FnMut(u64)) {}
        fn table(&self) -> &ravum_lang_ir::ir::HostTable {
            &self.0
        }
        fn call(&mut self, _: u32, _: Vec<HostVal>) -> Result<HostVal, String> {
            Err("argv unavailable".into())
        }
    }
    let ir = compile_source(SOURCE).unwrap();
    let mut host = Broken(ravum_lang_ir::ir::std_host_table());
    let (r, out) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host);
    assert_eq!(
        r.render(),
        "panic: host operation `std::env::args` failed: argv unavailable"
    );
    assert_eq!(out.stdout, "");
    let mut host = Broken(ravum_lang_ir::ir::std_host_table());
    let (r, out) = ravum_lang_jit::compile(&ir).unwrap().run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut host,
    );
    assert_eq!(
        r.render(),
        "panic: host operation `std::env::args` failed: argv unavailable"
    );
    assert_eq!(out.stdout, "");
}
