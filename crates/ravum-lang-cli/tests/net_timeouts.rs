//! DEC-1225-11: network timeouts are an `Err` identical on the publication
//! path, the interpreter and the JIT, and `det` records and replays them.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, StdHost, DEFAULT_STEPS};
use std::path::{Path, PathBuf};
use std::process::Command;

const CASE: &str = include_str!("../../../conformance/cases/run/net-timeouts/src/main.rv");
const EXPECTED: &str = "zero err: net: the timeout must be at least 1 millisecond\n\
read err: cannot read from the connection: timed out\n\
after err: cannot read from the connection: the connection is unusable after a timeout\n\
write err: cannot write to the connection: the connection is unusable after a timeout\n\
set err: cannot set the timeout: the connection is unusable after a timeout\n\
exact err: cannot read from the connection: timed out\n\
net: the timeout must be at least 1 millisecond\n\
async read err: cannot read from the connection: timed out\n\
async again err: cannot read from the connection: the connection is unusable after a timeout\n";

fn package(tag: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rv-timeouts-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"timeouts\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), source).unwrap();
    dir
}

fn run(dir: &Path, extra: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(dir)
        .args(extra)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{extra:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn timeouts_are_the_same_err_on_three_engines_and_under_replay() {
    let dir = package("engines", CASE);
    assert_eq!(run(&dir, &[]), EXPECTED, "publication");

    let journal = dir.join("run.rvlog").to_string_lossy().into_owned();
    let det = ["--profile", "det", "--seed", "7", "--record", &journal];
    assert_eq!(run(&dir, &det), EXPECTED, "record");
    let replay = ["--profile", "det", "--replay", &journal];
    assert_eq!(run(&dir, &replay), EXPECTED, "replay");

    let ir = compile_source(CASE).unwrap();
    let mut host = StdHost::new(vec![]);
    let (r, out) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host);
    assert!(r.render().starts_with("value"), "{}", r.render());
    assert_eq!(out.stdout, EXPECTED, "interpreter");

    let mut host = StdHost::new(vec![]);
    let (rj, out) = ravum_lang_jit::compile(&ir).unwrap().run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut host,
    );
    assert_eq!(rj.render(), r.render(), "{}", out.stderr);
    assert_eq!(out.stdout, EXPECTED, "JIT");
    let _ = std::fs::remove_dir_all(&dir);
}

/// STD-17.10: the limit bounds an operation that never has to wait, too: a
/// peer that floods, then (writes) a peer that never reads.
#[test]
fn a_socket_that_stays_ready_still_expires() {
    use std::io::Write;
    let flood = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let flood_port = flood.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for socket in flood.incoming() {
            let mut socket = socket.unwrap();
            std::thread::spawn(move || while socket.write_all(&[b'x'; 65536]).is_ok() {});
        }
    });
    // Never accepted: the system takes what its buffers hold, then no more.
    let deaf = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let deaf_port = deaf.local_addr().unwrap().port();
    let source = format!(
        r#"use std::io;
use std::net;
use std::task;

fn report(r: Result<String, Error>) -> () effects(io) {{
    match r {{
        Ok(_) => io::println("completed past the limit"),
        Err(e) => io::println(e.message.as_str()),
    }}
}}

fn client(port: &str, millis: u64) -> Result<TcpStream, Error> effects(net, alloc) {{
    let mut c: TcpStream = net::connect(port)?;
    net::set_timeout(&mut c, millis)?;
    Ok(c)
}}

async fn later(big: String) -> Result<(), Error> effects(io, net, async, alloc) {{
    let mut a: TcpStream = client("127.0.0.1:{flood_port}", 1u64)?;
    report(net::read_exact_async(&mut a, 16777216).await);
    report(net::read_exact_async(&mut a, 1).await);
    let mut b: TcpStream = client("127.0.0.1:{deaf_port}", 50u64)?;
    for i in 0..4 {{
        match net::write_str_async(&mut b, big.as_str()).await {{
            Ok(_) => {{}}
            Err(e) => {{
                io::println(e.message.as_str());
                break;
            }}
        }}
    }}
    Ok(())
}}

fn main() -> Result<(), Error> effects(io, net, async, alloc) {{
    let mut big: String = String::from("0123456789abcdef");
    for i in 0..22 {{
        let copy: String = big.clone();
        big.push_str(copy.as_str());
    }}
    let mut a: TcpStream = client("127.0.0.1:{flood_port}", 1u64)?;
    report(net::read_exact(&mut a, 16777216));
    let mut b: TcpStream = client("127.0.0.1:{deaf_port}", 50u64)?;
    // A system may take a whole first write (Windows does): write until the
    // peer's silence is felt.
    for i in 0..4 {{
        match net::write_str(&mut b, big.as_str()) {{
            Ok(_) => {{}}
            Err(e) => {{
                io::println(e.message.as_str());
                break;
            }}
        }}
    }}
    task::block_on(later(big))
}}
"#
    );
    let expected = "cannot read from the connection: timed out\n\
cannot write to the connection: timed out\n\
cannot read from the connection: timed out\n\
cannot read from the connection: the connection is unusable after a timeout\n\
cannot write to the connection: timed out\n";
    let dir = package("flood", &source);
    assert_eq!(run(&dir, &[]), expected, "publication");

    let ir = compile_source(&source).unwrap();
    let mut host = StdHost::new(vec![]);
    let (r, out) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host);
    assert!(r.render().starts_with("value"), "{}", r.render());
    assert_eq!(out.stdout, expected, "interpreter");

    let mut host = StdHost::new(vec![]);
    let (rj, out) = ravum_lang_jit::compile(&ir).unwrap().run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut host,
    );
    assert_eq!(rj.render(), r.render(), "{}", out.stderr);
    assert_eq!(out.stdout, expected, "JIT");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The fixed limit of `http::get`: 30 s of real time, hence not in the default run.
#[test]
#[ignore = "waits 30 s"]
fn http_get_gives_up_on_a_silent_server_after_thirty_seconds() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let source = format!(
        "use std::http;\nuse std::io;\n\nfn main() -> () effects(io, net, alloc) {{\n    \
         match http::get(\"http://127.0.0.1:{port}/\") {{\n        Ok(r) => drop(r),\n        \
         Err(e) => io::println(e.message.as_str()),\n    }}\n}}\n"
    );
    let dir = package("http", &source);
    let started = std::time::Instant::now();
    assert_eq!(
        run(&dir, &[]),
        "cannot read from the connection: timed out\n"
    );
    assert!(started.elapsed().as_secs() >= 29);
    let _ = std::fs::remove_dir_all(&dir);
}
