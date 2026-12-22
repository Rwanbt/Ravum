//! IR v1.23 (DEC-1220-1, decision of 2026-12-20): the opaque runtime types
//! `Channel`/`Sender`/`Receiver` (of `i64`), `TcpListener` and `TcpStream`
//! cross the IR as **typed handles** managed by the standard host table
//! (`ravum-std-host-6`). Three engines — `ravum-lang run` (rustc), the
//! interpreter and the JIT with `StdHost` — print the same bytes, including
//! the drops Rust makes when an owner returns (a `Sender` moved into a
//! function, a connection accepted in a helper).

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, run_with_output, RunOutcome, StdHost, DEFAULT_STEPS};

const SOURCE: &str = r#"use std::io;
use std::net;
use std::http;
use std::sync;

fn produce(out: Sender<i64>, base: i64) -> () effects(thread) {
    for i in 0..3 {
        let sent: bool = sync::send(&out, base + (i as i64));
        drop(sent);
    }
}

fn serve_one(listener: &TcpListener) -> Result<(), Error> effects(net, alloc) {
    let mut s: TcpStream = net::accept(listener)?;
    net::write_str(&mut s, "hello\r\nwörld")?;
    Ok(())
}

fn early() -> String effects(net, alloc) {
    match net::listen("127.0.0.1:0") {
        Ok(l) => {
            let mut addr: String = String::from("127.0.0.1:");
            addr.push_str(net::local_port(&l).to_string().as_str());
            return addr;
        }
        Err(e) => drop(e),
    }
    return String::new();
}

fn main() -> Result<(), Error> effects(io, net, thread, alloc) {
    match net::listen("127.0.0.1:0") {
        Ok(l) => drop(l),
        Err(e) => io::println(e.message.as_str()),
    }
    let mut attempt: i32 = 0;
    let mut endpoint: String = early();
    while attempt < 2 {
        match net::connect(endpoint.as_str()) {
            Ok(conn) => { drop(conn); io::println("leaked"); }
            Err(e) => drop(e),
        }
        attempt = attempt + 1;
        match net::listen("127.0.0.1:0") {
            Ok(l) => {
                let owner: TcpListener = l;
                endpoint = String::from("127.0.0.1:");
                endpoint.push_str(net::local_port(&owner).to_string().as_str());
                if attempt == 1 { continue; }
                break;
            }
            Err(e) => io::println(e.message.as_str()),
        }
    }
    let probe: Result<TcpStream, Error> = net::connect(endpoint.as_str());
    io::println(if probe.is_err() { "closed on break" } else { "leaked" });
    let c: Channel<i64> = sync::channel();
    let tx: Sender<i64> = sync::sender(&c);
    let tx2: Sender<i64> = sync::clone_sender(&tx);
    let rx: Receiver<i64> = sync::receiver(c);
    produce(tx, 10);
    produce(tx2, 20);
    let mut sum: i64 = 0;
    let mut count: i64 = 0;
    let mut done: bool = false;
    while !done {
        match sync::recv(&rx) {
            Some(v) => {
                sum = sum + v;
                count = count + 1;
            }
            None => {
                done = true;
            }
        }
    }
    io::println(sum.to_string().as_str());
    io::println(count.to_string().as_str());
    let c2: Channel<i64> = sync::channel();
    let tx3: Sender<i64> = sync::sender(&c2);
    let rx2: Receiver<i64> = sync::receiver(c2);
    io::println(if sync::send(&tx3, 1) { "sent" } else { "closed" });
    drop(rx2);
    io::println(if sync::send(&tx3, 2) { "sent" } else { "closed" });

    let listener: TcpListener = net::listen("127.0.0.1:0")?;
    let mut addr: String = String::from("127.0.0.1:");
    addr.push_str(net::local_port(&listener).to_string().as_str());
    let mut client: TcpStream = net::connect(addr.as_str())?;
    serve_one(&listener)?;
    let mut reading: bool = true;
    while reading {
        match net::read_line(&mut client)? {
            Some(line) => {
                let mut t: String = String::from("line: ");
                t.push_str(line.as_str());
                io::println(t.as_str());
            }
            None => {
                io::println("eof");
                reading = false;
            }
        }
    }
    match net::read_exact(&mut client, 3) {
        Ok(t) => io::println(t.as_str()),
        Err(e) => io::println(e.message.as_str()),
    }
    let mut other: TcpStream = net::connect(addr.as_str())?;
    let mut server: TcpStream = net::accept(&listener)?;
    net::write_str(&mut other, "abcdé")?;
    let got: String = net::read_exact(&mut server, 6)?;
    io::println(got.as_str());
    net::write_str(&mut other, "POST /echo HTTP/1.1\r\nX-Test: ok\r\nContent-Length: 3\r\n\r\nhé")?;
    let request: HttpRequest = http::read_request(&mut server)?;
    io::println(http::method(&request).as_str());
    io::println(http::path(&request).as_str());
    io::println(http::body(&request).as_str());
    match http::header(&request, "x-test") {
        Some(text) => io::println(text.as_str()),
        None => io::println("missing"),
    }
    match http::header(&request, "absent") {
        Some(text) => io::println(text.as_str()),
        None => io::println("absent"),
    }
    let mut invalid_client: TcpStream = net::connect(addr.as_str())?;
    let mut invalid_server: TcpStream = net::accept(&listener)?;
    net::write_str(&mut invalid_client, "BAD\r\n")?;
    match http::read_request(&mut invalid_server) {
        Ok(bad) => drop(bad),
        Err(e) => io::println(e.message.as_str()),
    }
    let invalid: Result<(), Error> = http::respond(&mut server, 200, "bad\nheader", "");
    io::println(if invalid.is_err() { "invalid" } else { "sent" });
    http::respond(&mut server, 201, "text/plain", "hé")?;
    match net::read_line(&mut other)? {
        Some(line) => io::println(line.as_str()),
        None => io::println("missing"),
    }
    drop(listener);
    let refused: Result<TcpStream, Error> = net::connect(addr.as_str());
    io::println(if refused.is_ok() { "connect: ok" } else { "connect: err" });
    let bad: Result<TcpListener, Error> = net::listen("256.0.0.1:0");
    io::println(if bad.is_err() { "bad address: err" } else { "bad address: ok" });
    Ok(())
}
"#;

const EXPECTED: &str = "closed on break\n96\n6\nsent\nclosed\nline: hello\nline: wörld\neof\n\
cannot read from the connection: failed to fill whole buffer\nabcdé\nPOST\n/echo\nhé\nok\nabsent\nhttp: malformed request line\ninvalid\nHTTP/1.1 201 Created\nconnect: err\nbad address: err\n";

fn package(tag: &str, source: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rv-handles-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"handles\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), source).unwrap();
    dir
}

#[test]
fn channels_and_tcp_print_the_same_bytes_on_three_engines() {
    let pkg = package("oracle", SOURCE);
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&pkg)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "rustc path failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let reference = String::from_utf8(out.stdout).unwrap();
    // The expected bytes, so that agreement is not agreement on nothing.
    assert_eq!(reference, EXPECTED);

    let ir = compile_source(SOURCE).unwrap();
    assert_eq!(
        ir.host.as_ref().map(|t| t.version.as_str()),
        Some("ravum-std-host-6")
    );
    let mut host = StdHost::new(vec!["handles".into()]);
    let (r, output) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host);
    assert!(
        r.render().starts_with("value"),
        "{}: {}",
        r.render(),
        output.stderr
    );
    assert_eq!(output.stdout, reference, "interpreter");

    let compiled = ravum_lang_jit::compile(&ir).unwrap();
    let mut host = StdHost::new(vec!["handles".into()]);
    let (rj, jout) = compiled.run_with_host("main", ravum_lang_jit::DEFAULT_FUEL, &mut host);
    assert_eq!(rj.render(), r.render(), "{}", jout.stderr);
    assert_eq!(jout.stdout, reference, "JIT");
    let _ = std::fs::remove_dir_all(&pkg);
}

#[test]
fn a_handle_module_never_runs_without_its_host_on_any_engine() {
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
    // A host of an older table is refused before the first instruction.
    let mut old = StdHost::legacy_v2(vec![]);
    let (r, out) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut old);
    assert!(matches!(&r, RunOutcome::Fault(_)), "{}", r.render());
    assert_eq!(out.stdout, "");
    let mut old = StdHost::legacy_v2(vec![]);
    let (r, out) = ravum_lang_jit::compile(&ir).unwrap().run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut old,
    );
    assert!(
        matches!(&r, RunOutcome::Fault(s) if s.contains("host table mismatch")),
        "{}",
        r.render()
    );
    assert_eq!(out.stdout, "");
}

/// Both engines with the standard host: (outcome, stdout).
fn both(source: &str) -> [(String, String); 2] {
    let ir = compile_source(source).unwrap();
    let mut host = StdHost::new(vec![]);
    let (r, out) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host);
    let mut host = StdHost::new(vec![]);
    let (rj, jout) = ravum_lang_jit::compile(&ir).unwrap().run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut host,
    );
    [(r.render(), out.stdout), (rj.render(), jout.stdout)]
}

#[test]
fn a_wait_no_one_could_end_is_a_fault_never_an_invented_none() {
    // `recv` while a `Sender` is still held: rustc would wait forever (no
    // other thread); this program starts none, so nothing could ever send.
    let channel = r#"use std::io;
use std::sync;
fn main() -> () effects(io, thread, alloc) {
    let c: Channel<i64> = sync::channel();
    let tx: Sender<i64> = sync::sender(&c);
    let rx: Receiver<i64> = sync::receiver(c);
    io::println(if sync::send(&tx, 5) { "sent" } else { "closed" });
    match sync::recv(&rx) {
        Some(v) => io::println(v.to_string().as_str()),
        None => io::println("none"),
    }
    match sync::recv(&rx) {
        Some(v) => io::println(v.to_string().as_str()),
        None => io::println("none"),
    }
}
"#;
    for (r, out) in both(channel) {
        assert_eq!(out, "sent\n5\n", "stopped before inventing a value");
        assert!(
            r.starts_with("fault: host operation `std::sync::recv_ready`: deadlock: "),
            "{r}"
        );
    }
    // A read whose other end is held by this same program, still open.
    let socket = r#"use std::io;
use std::net;
fn main() -> Result<(), Error> effects(io, net, alloc) {
    let listener: TcpListener = net::listen("127.0.0.1:0")?;
    let mut addr: String = String::from("127.0.0.1:");
    addr.push_str(net::local_port(&listener).to_string().as_str());
    let mut client: TcpStream = net::connect(addr.as_str())?;
    let mut server: TcpStream = net::accept(&listener)?;
    net::write_str(&mut server, "one\n")?;
    match net::read_line(&mut client)? {
        Some(l) => io::println(l.as_str()),
        None => io::println("eof"),
    }
    match net::read_line(&mut client)? {
        Some(l) => io::println(l.as_str()),
        None => io::println("eof"),
    }
    Ok(())
}
"#;
    for (r, out) in both(socket) {
        assert_eq!(out, "one\n");
        assert!(
            r.starts_with("fault: host operation `std::net::read_line_ready`: deadlock: "),
            "{r}"
        );
    }
}

#[test]
fn handles_in_positions_the_ir_cannot_drop_are_refused_by_name() {
    let refused = |body: &str| {
        let src = format!("use std::io;\nuse std::net;\nuse std::sync;\n{body}\n");
        match compile_source(&src) {
            Err(ravum_lang_ir::CompileError::Lower(e)) => e.to_string(),
            other => panic!("accepted or rejected otherwise: {other:?}\n{src}"),
        }
    };
    // Bound in an inner scope (Rust drops it at the end of the block).
    let e = refused(
        "fn main() -> Result<(), Error> effects(net, alloc) {\n    if true {\n        let l: TcpListener = net::listen(\"127.0.0.1:0\")?;\n        drop(l);\n    }\n    Ok(())\n}",
    );
    assert!(
        e.contains("opaque runtime handle `TcpListener` bound in an inner scope"),
        "{e}"
    );
    // Named scrutinees require conditional move analysis.
    let e = refused(
        "fn main() -> () effects(io, net, alloc) {\n    let result: Result<TcpListener, Error> = net::listen(\"127.0.0.1:0\");\n    match result {\n        Ok(l) => drop(l),\n        Err(e) => io::println(e.message.as_str()),\n    }\n}",
    );
    assert!(e.contains("non-temporary or escaping match pattern"), "{e}");
    // A temporary borrowed then dropped mid-statement.
    let e = refused(
        "fn main() -> Result<(), Error> effects(io, net, alloc) {\n    io::println(net::local_port(&net::listen(\"127.0.0.1:0\")?).to_string().as_str());\n    Ok(())\n}",
    );
    assert!(e.contains("as a temporary in this position"), "{e}");
    // A channel of another element type.
    let e = refused(
        "fn main() -> () effects(thread, alloc) {\n    let c: Channel<Vec<i64>> = sync::channel();\n    drop(c);\n}",
    );
    assert!(e.contains("a channel carries a scalar"), "{e}");
}

#[test]
fn incomplete_local_http_body_is_a_fault() {
    let source = r#"use std::net;
use std::http;
fn main() -> Result<(), Error> effects(net, alloc) {
    let listener: TcpListener = net::listen("127.0.0.1:0")?;
    let mut addr: String = String::from("127.0.0.1:");
    addr.push_str(net::local_port(&listener).to_string().as_str());
    let mut client: TcpStream = net::connect(addr.as_str())?;
    let mut server: TcpStream = net::accept(&listener)?;
    net::write_str(&mut client, "POST / HTTP/1.1\r\nContent-Length: 2\r\n\r\nx")?;
    let request: HttpRequest = http::read_request(&mut server)?;
    drop(request);
    Ok(())
}
"#;
    for (r, _) in both(source) {
        assert!(
            r.starts_with("fault: host operation `std::http::read_request`: deadlock:"),
            "{r}"
        );
    }
}

#[test]
fn http_client_errors_match_and_self_requests_fault() {
    let errors = r#"use std::http;
use std::io;
use std::net;
fn main() -> Result<(), Error> effects(io, net, alloc) {
    let listener: TcpListener = net::listen("127.0.0.1:0")?;
    let mut url: String = String::from("http://127.0.0.1:");
    url.push_str(net::local_port(&listener).to_string().as_str());
    url.push_str("/");
    drop(listener);
    let refused: Result<HttpResponse, Error> = http::get(url.as_str());
    io::println(if refused.is_err() { "refused is Err" } else { "?" });
    match http::post("https://127.0.0.1/", "text/plain", "x") {
        Ok(r) => drop(r),
        Err(e) => io::println(e.message.as_str()),
    }
    Ok(())
}
"#;
    for (r, out) in both(errors) {
        assert!(r.starts_with("value"), "{r}");
        assert_eq!(
            out,
            "refused is Err\nhttp: https is not supported (no TLS in Core 1.0)\n"
        );
    }
    let own = r#"use std::http;
use std::net;
fn main() -> Result<(), Error> effects(net, alloc) {
    let listener: TcpListener = net::listen("127.0.0.1:0")?;
    let mut url: String = String::from("http://127.0.0.1:");
    url.push_str(net::local_port(&listener).to_string().as_str());
    let reply: HttpResponse = http::get(url.as_str())?;
    drop(reply);
    Ok(())
}
"#;
    for (r, _) in both(own) {
        assert!(
            r.starts_with("fault: host operation `std::http::get`: deadlock:"),
            "{r}"
        );
    }
}
