//! `http::get` / `http::post` refuse control characters in the URL, identically
//! under the interpreter, the JIT and `rustc`, before anything is sent.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, StdHost, DEFAULT_STEPS};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::mpsc;

/// A server that answers every connection and reports each one.
fn server() -> (u16, mpsc::Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    let (seen, connections) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let _ = seen.send(());
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        }
    });
    (port, connections)
}

fn program(port: u16) -> String {
    let mut source = String::from(
        r#"use std::http;
use std::io;
fn main() -> () effects(io, net, alloc) {
"#,
    );
    for (index, url) in [
        r"http://127.0.0.1:PORT/a\r\nInjected: 1",
        r"http://127.0.0.1:PORT/a\nb",
        r"http://127.0.0.1:PORT/a\tb",
        r"http://127.0.0.1:PORT\r\nInjected: 1/",
    ]
    .iter()
    .enumerate()
    {
        let url = url.replace("PORT", &port.to_string());
        for (name, call) in [
            ("g", format!("http::get(\"{url}\")")),
            ("p", format!("http::post(\"{url}\", \"text/plain\", \"x\")")),
        ] {
            source.push_str(&format!(
                "    let {name}{index}: Result<HttpResponse, Error> = {call};\n    \
                 io::println(if {name}{index}.is_err() {{ \"refused\" }} else {{ \"sent\" }});\n"
            ));
        }
    }
    source.push_str("}\n");
    source
}

const EXPECTED: &str = "refused\n";

#[test]
fn interpreter_and_jit_refuse_control_characters() {
    let (port, connections) = server();
    let ir = compile_source(&program(port)).expect("compile");
    let mut host = StdHost::new(vec![]);
    let (outcome, output) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host);
    assert_eq!(output.stdout, EXPECTED.repeat(8), "{}", outcome.render());
    let mut host = StdHost::new(vec![]);
    let (outcome, output) = ravum_lang_jit::compile(&ir).expect("jit").run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut host,
    );
    assert_eq!(output.stdout, EXPECTED.repeat(8), "{}", outcome.render());
    assert!(connections.try_recv().is_err(), "nothing may be sent");
}

#[test]
fn rustc_refuses_control_characters() {
    let (port, connections) = server();
    let dir = std::env::temp_dir().join(format!("ravum-http-url-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let file = dir.join("urls.rv");
    std::fs::write(&file, program(port)).expect("write source");
    let output = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&file)
        .output()
        .expect("run");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        EXPECTED.repeat(8),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(connections.try_recv().is_err(), "nothing may be sent");
    let _ = std::fs::remove_dir_all(&dir);
}
