//! Generative oracle for loopback TCP and HTTP: publication (`run`) vs IR
//! interpreter vs JIT. Every listener takes port 0 and every program prints
//! from one side of each exchange in an order the source fixes, so neither the
//! ports nor the readiness of sockets reach stdout. A deadline either never
//! ends (600 000 s) or guards a read nobody will ever answer.
//!
//! Generated, one flavour per program (the IR refuses tasks beside threads):
//! blocking `std::net` on one thread (both directions, chunked writes,
//! `read_line`, `read_exact` including a cut in a UTF-8 character, end of
//! stream); a server thread with sequential or concurrent client threads; an
//! HTTP server thread with `http::get`/`post` and hand-written requests whose
//! response bytes are printed (and refused URLs); async echo and HTTP servers
//! as tasks with client tasks, and `task::timeout` around socket reads.
//! Not generated: `read_exact` past what was sent on a live socket, writes to
//! a closed peer, unread data at close, messages larger than the socket
//! buffers, STD-19.3 limits, peers outside the program.
//!
//! Long campaign: `RAVUM_NET_SEED=0 RAVUM_NET_COUNT=300
//! cargo test --release -p ravum-lang-cli --test random_net -- --ignored --nocapture`

mod random_engines;

use std::collections::BTreeMap;
use std::fmt::Write;

use random_engines::{campaign_range, differs, in_process, Package, Rng};
use ravum_lang_ir::compile_source;

const ALPHABET: [&str; 12] = [
    "a", "b", "Z", "7", " ", "é", "€", "日", "\\t", "\\\"", ":", "/",
];

fn word(rng: &mut Rng, max: u64) -> String {
    (0..rng.below(max)).map(|_| *rng.pick(&ALPHABET)).collect()
}

/// Cut a literal made of ALPHABET units (escapes stay whole) in up to 3 parts.
fn chunks(rng: &mut Rng, text: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if parts.len() < 3 && rng.chance(5) {
            parts.push(String::new());
        }
        let last = parts.last_mut().unwrap();
        last.push(c);
        if c == '\\' {
            last.extend(chars.next());
        }
    }
    parts.retain(|p| !p.is_empty());
    parts
}

/// Bytes of a literal of the source.
fn bytes(text: &str) -> usize {
    text.len() - text.matches('\\').count()
}

fn write_all(rng: &mut Rng, stream: &str, text: &str, call: &str, await_: &str) -> String {
    chunks(rng, text)
        .iter()
        .map(|c| format!("    drop({call}(&mut {stream}, \"{c}\"){await_});\n"))
        .collect()
}

const COMMON: &str = r#"use std::io;
use std::net;

fn listen() -> Result<TcpListener, Error> effects(net, alloc) {
    let first: TcpListener = net::listen("127.0.0.1:0")?;
    let port: u16 = net::local_port(&first);
    if port == 38765u16 || port == 38767u16 {
        return net::listen("127.0.0.1:0");
    }
    return Ok(first);
}

fn here(prefix: &str, port: u16) -> String effects(alloc) {
    let mut s: String = String::from(prefix);
    s.push_str("127.0.0.1:");
    s.push_str(port.to_string().as_str());
    return s;
}

fn show(tag: &str, text: &str) -> () effects(io, alloc) {
    let mut s: String = String::from(tag);
    s.push_str(" [");
    s.push_str(text);
    s.push_str("] ");
    s.push_str(text.len().to_string().as_str());
    io::println(s.as_str());
}

fn shown_line(tag: &str, got: Result<Option<String>, Error>) -> bool effects(io, alloc) {
    match got {
        Ok(line) => {
            match line {
                Some(text) => { show(tag, text.as_str()); return true; }
                None => { show(tag, "<eof>"); return false; }
            }
        }
        Err(e) => { show(tag, "<error>"); return false; }
    }
}

fn shown_text(tag: &str, got: Result<String, Error>) -> () effects(io, alloc) {
    match got {
        Ok(text) => show(tag, text.as_str()),
        Err(e) => show(tag, "<error>"),
    }
}
"#;

/// Both ends on one thread: every read asks for bytes already sent.
fn single(rng: &mut Rng, b: u64, items: &mut String) -> String {
    let mut body = String::new();
    for x in 0..1 + rng.below(5) {
        let (from, to) = *rng.pick(&[("client", "server"), ("server", "client")]);
        let lines: Vec<String> = (0..1 + rng.below(3)).map(|_| word(rng, 12)).collect();
        let ends: Vec<&str> = lines
            .iter()
            .map(|_| *rng.pick(&["\\n", "\\r\\n"]))
            .collect();
        let message: String = lines
            .iter()
            .zip(&ends)
            .map(|(l, e)| format!("{l}{e}"))
            .collect();
        body.push_str(&write_all(rng, from, &message, "net::write_str", ""));
        if rng.chance(2) {
            for _ in &lines {
                writeln!(
                    body,
                    "    drop(shown_line(\"l{x}\", net::read_line(&mut {to})));"
                )
                .unwrap();
            }
        } else {
            let mut left = bytes(&message);
            while left > 0 {
                // A cut in a character is an `Err` in every engine or none.
                let n = 1 + rng.below(left as u64) as usize;
                writeln!(
                    body,
                    "    shown_text(\"x{x}\", net::read_exact(&mut {to}, {n}usize));"
                )
                .unwrap();
                left -= n;
            }
        }
    }
    if rng.chance(2) {
        let (from, to) = *rng.pick(&[("client", "server"), ("server", "client")]);
        let tail = word(rng, 8);
        body.push_str(&write_all(rng, from, &tail, "net::write_str", ""));
        writeln!(body, "    drop({from});").unwrap();
        for _ in 0..2 {
            writeln!(
                body,
                "    drop(shown_line(\"end\", net::read_line(&mut {to})));"
            )
            .unwrap();
        }
        writeln!(
            body,
            "    shown_text(\"past\", net::read_exact(&mut {to}, 3usize));"
        )
        .unwrap();
    }
    writeln!(
        items,
        "fn single{b}() -> Result<(), Error> effects(io, net, alloc) {{\n    \
         let listener: TcpListener = listen()?;\n    \
         let addr: String = here(\"\", net::local_port(&listener));\n    \
         let mut client: TcpStream = net::connect(addr.as_str())?;\n    \
         let mut server: TcpStream = net::accept(&listener)?;\n{body}    Ok(())\n}}\n"
    )
    .unwrap();
    format!("    drop(single{b}());\n")
}

/// A server thread that answers each line until the client closes.
fn threaded(rng: &mut Rng, b: u64, items: &mut String) -> String {
    let clients = 1 + rng.below(3);
    let prefix = word(rng, 4);
    writeln!(
        items,
        "fn serve{b}(listener: TcpListener) -> () effects(net, alloc) {{\n    \
         for i in 0..{clients} {{\n        match net::accept(&listener) {{\n            \
         Ok(conn) => {{\n                let mut s: TcpStream = conn;\n                \
         let mut open: bool = true;\n                let mut n: i64 = 0;\n                \
         while open {{\n                    match net::read_line(&mut s) {{\n                        \
         Ok(line) => {{\n                            match line {{\n                                \
         Some(text) => {{\n                                    n = n + 1;\n                                    \
         let mut reply: String = String::from(\"{prefix}\");\n                                    \
         reply.push_str(n.to_string().as_str());\n                                    \
         reply.push_str(text.as_str());\n                                    reply.push_str(\"\\n\");\n                                    \
         drop(net::write_str(&mut s, reply.as_str()));\n                                }}\n                                \
         None => {{ open = false; }}\n                            }}\n                        }}\n                        \
         Err(e) => {{ open = false; }}\n                    }}\n                }};\n            }}\n            \
         Err(e) => drop(e),\n        }}\n    }}\n}}\n"
    )
    .unwrap();
    let concurrent = rng.chance(2);
    let mut spawns = String::new();
    let mut joins = String::new();
    let mut calls = String::new();
    for c in 0..clients {
        let mut body = String::new();
        let lines = rng.below(4);
        for _ in 0..lines {
            let mut line = word(rng, 10);
            line.push_str("\\n");
            body.push_str(&write_all(rng, "s", &line, "net::write_str", ""));
        }
        // Read every reply, so closing never resets the connection.
        for l in 0..lines {
            if concurrent {
                writeln!(body, "    match net::read_line(&mut s) {{ Ok(line) => {{ match line {{ Some(t) => {{ all.push_str(t.as_str()); all.push_str(\"|\"); }} None => {{ all.push_str(\"eof{l}\"); }} }} }} Err(e) => {{ all.push_str(\"err\"); }} }}").unwrap();
            } else {
                writeln!(
                    body,
                    "    drop(shown_line(\"r{c}\", net::read_line(&mut s)));"
                )
                .unwrap();
            }
        }
        writeln!(
            items,
            "fn ask{b}_{c}(port: u16) -> String effects(io, net, alloc) {{\n    \
             let mut all: String = String::from(\"c{c}:\");\n    \
             let addr: String = here(\"\", port);\n    \
             match net::connect(addr.as_str()) {{\n        Ok(conn) => {{\n        \
             let mut s: TcpStream = conn;\n{body}        }}\n        \
             Err(e) => {{ all.push_str(\"refused\"); }}\n    }}\n    return all;\n}}\n"
        )
        .unwrap();
        if concurrent {
            writeln!(
                spawns,
                "    let t{c}: JoinHandle<String> = thread::spawn(ask{b}_{c}, port);"
            )
            .unwrap();
            writeln!(joins, "    io::println(thread::join(t{c}).as_str());").unwrap();
        } else {
            writeln!(calls, "    io::println(ask{b}_{c}(port).as_str());").unwrap();
        }
    }
    writeln!(
        items,
        "fn group{b}() -> Result<(), Error> effects(io, net, thread, alloc) {{\n    \
         let listener: TcpListener = listen()?;\n    \
         let port: u16 = net::local_port(&listener);\n    \
         let server: JoinHandle<()> = thread::spawn(serve{b}, listener);\n\
         {spawns}{calls}{joins}    thread::join(server);\n    Ok(())\n}}\n"
    )
    .unwrap();
    format!("    drop(group{b}());\n")
}

const STATUSES: [u64; 7] = [200, 201, 204, 302, 404, 500, 599];
const TYPES: [&str; 3] = ["text/plain", "application/json", "x/y; z=1"];

/// A request written by hand; the server reads all of it.
fn raw_request(rng: &mut Rng) -> String {
    if rng.chance(5) {
        return (*rng.pick(&["BAD\\r\\n", "GET\\r\\n", "GET /a\\r\\n"])).to_string();
    }
    let body = if rng.chance(2) {
        word(rng, 20)
    } else {
        String::new()
    };
    let method = *rng.pick(&["GET", "POST", "PUT", "DELETE"]);
    let eol = "\\r\\n";
    let mut r = format!("{method} /p{} HTTP/1.1{eol}", rng.below(9));
    if rng.chance(2) {
        let name = *rng.pick(&["X-Tag", "x-tag", "X-TAG"]);
        write!(r, "{name}:  v{} {eol}", rng.below(9)).unwrap();
    }
    if !body.is_empty() || rng.chance(3) {
        write!(r, "Content-Length: {}{eol}", bytes(&body)).unwrap();
    }
    write!(r, "{eol}{body}").unwrap();
    r
}

fn respond_table(rng: &mut Rng) -> (u64, &'static str) {
    (*rng.pick(&STATUSES), *rng.pick(&TYPES))
}

const ANSWER: &str = r#"
fn answer_text(request: &HttpRequest) -> String effects(alloc) {
    let mut reply: String = http::method(request);
    reply.push_str(" ");
    reply.push_str(http::path(request).as_str());
    reply.push_str(" ");
    reply.push_str(http::header(request, "x-tag").unwrap_or(String::from("-")).as_str());
    reply.push_str(" ");
    reply.push_str(http::body(request).as_str());
    return reply;
}
"#;

/// An HTTP server thread and a client that prints what it gets.
fn http_threaded(rng: &mut Rng, b: u64, items: &mut String) -> String {
    let requests = 1 + rng.below(4);
    let (status, kind) = respond_table(rng);
    writeln!(
        items,
        "fn web{b}(listener: TcpListener) -> () effects(net, alloc) {{\n    \
         for i in 0..{requests} {{\n        match net::accept(&listener) {{\n            \
         Ok(conn) => {{\n                let mut s: TcpStream = conn;\n                \
         match http::read_request(&mut s) {{\n                    \
         Ok(request) => {{ let reply: String = answer_text(&request); drop(http::respond(&mut s, {status}, \"{kind}\", reply.as_str())); }}\n                    \
         Err(e) => {{ drop(http::respond(&mut s, 400, \"text/plain\", \"bad request\")); }}\n                \
         }}\n            }}\n            Err(e) => drop(e),\n        }}\n    }}\n}}\n"
    )
    .unwrap();
    let mut body = String::new();
    for r in 0..requests {
        let path = format!("/h{}", rng.below(9));
        let got = format!(
            "{{ Ok(a) => {{ io::println(http::status(&a).to_string().as_str()); show(\"body\", http::response_body(&a).as_str()); }} Err(e) => io::println(\"failed {r}\"), }}"
        );
        match rng.below(3) {
            0 => writeln!(body, "    let mut u{r}: String = here(\"http://\", port);\n    u{r}.push_str(\"{path}\");\n    match http::get(u{r}.as_str()) {got}").unwrap(),
            1 => {
                let sent = word(rng, 30);
                let kind = *rng.pick(&TYPES);
                writeln!(body, "    let mut u{r}: String = here(\"http://\", port);\n    u{r}.push_str(\"{path}\");\n    match http::post(u{r}.as_str(), \"{kind}\", \"{sent}\") {got}").unwrap();
            }
            _ => {
                let request = raw_request(rng);
                writeln!(body, "    let a{r}: String = here(\"\", port);\n    let mut s{r}: TcpStream = net::connect(a{r}.as_str())?;").unwrap();
                body.push_str(&write_all(rng, &format!("s{r}"), &request, "net::write_str", ""));
                writeln!(body, "    let mut more{r}: bool = true;\n    while more{r} {{ more{r} = shown_line(\"w{r}\", net::read_line(&mut s{r})); }};").unwrap();
            }
        }
    }
    if rng.chance(3) {
        let url = *rng.pick(&[
            "https://127.0.0.1/",
            "ftp://127.0.0.1/",
            "http://no.invalid/",
        ]);
        writeln!(body, "    let bad: Result<HttpResponse, Error> = http::get(\"{url}\");\n    io::println(if bad.is_err() {{ \"refused\" }} else {{ \"?\" }});").unwrap();
    }
    writeln!(
        items,
        "fn site{b}() -> Result<(), Error> effects(io, net, thread, alloc) {{\n    \
         let listener: TcpListener = listen()?;\n    \
         let port: u16 = net::local_port(&listener);\n    \
         let server: JoinHandle<()> = thread::spawn(web{b}, listener);\n\
         {body}    thread::join(server);\n    Ok(())\n}}\n"
    )
    .unwrap();
    format!("    drop(site{b}());\n")
}

const ASYNC_EFFECTS: &str = "effects(io, net, async, alloc, nondet)";

/// An echo or HTTP server task and client tasks on the same executor.
fn tasks(rng: &mut Rng, b: u64, items: &mut String) -> String {
    let http_server = rng.chance(2);
    let connections = 1 + rng.below(4);
    let (status, kind) = respond_table(rng);
    let prefix = word(rng, 4);
    if http_server {
        writeln!(
            items,
            "async fn handle{b}(conn: TcpStream) -> () {ASYNC_EFFECTS} {{\n    \
             let mut s: TcpStream = conn;\n    \
             match http::read_request_async(&mut s).await {{\n        \
             Ok(request) => {{ let reply: String = answer_text(&request); drop(http::respond_async(&mut s, {status}, \"{kind}\", reply.as_str()).await); }}\n        \
             Err(e) => {{ drop(http::respond_async(&mut s, 400, \"text/plain\", \"bad request\").await); }}\n    }}\n}}\n"
        )
        .unwrap();
    } else {
        writeln!(
            items,
            "async fn handle{b}(conn: TcpStream) -> () {ASYNC_EFFECTS} {{\n    \
             let mut s: TcpStream = conn;\n    let mut open: bool = true;\n    \
             while open {{\n        match net::read_line_async(&mut s).await {{\n            \
             Ok(line) => {{\n                match line {{\n                    \
             Some(text) => {{ let mut reply: String = String::from(\"{prefix}\"); reply.push_str(text.as_str()); reply.push_str(\"\\n\"); drop(net::write_str_async(&mut s, reply.as_str()).await); }}\n                    \
             None => {{ open = false; }}\n                }}\n            }}\n            \
             Err(e) => {{ open = false; }}\n        }}\n    }};\n}}\n"
        )
        .unwrap();
    }
    writeln!(
        items,
        "async fn serve{b}(listener: TcpListener) -> () {ASYNC_EFFECTS} {{\n    \
         for i in 0..{connections} {{\n        match net::accept_async(&listener).await {{\n            \
         Ok(stream) => task::spawn(handle{b}(stream)),\n            \
         Err(e) => io::println(\"accept failed\"),\n        }}\n    }}\n}}\n"
    )
    .unwrap();
    let mut calls = String::new();
    for c in 0..connections {
        let mut body = String::new();
        match rng.below(3) {
            // A reply that never comes: the deadline ends the read.
            0 => {
                let ms = if rng.chance(4) { 0 } else { 1 + rng.below(30) };
                let part = word(rng, 6);
                writeln!(
                    items,
                    "async fn quiet{b}_{c}(conn: TcpStream) -> i64 {ASYNC_EFFECTS} {{\n    \
                     let mut s: TcpStream = conn;\n    let held: String = String::from(\"{part}\");\n\
                     {sent}    match net::read_line_async(&mut s).await {{ Ok(line) => 1, Err(e) => 2 }}\n}}\n",
                    sent = if ms == 0 { String::new() } else { write_all(rng, "s", &part, "net::write_str_async", ".await") }
                )
                .unwrap();
                writeln!(body, "    let addr: String = here(\"\", port);\n    match net::connect_async(addr.as_str()).await {{\n        Ok(conn) => {{ match task::timeout({ms}u64, quiet{b}_{c}(conn)).await {{ Some(v) => io::println(v.to_string().as_str()), None => io::println(\"expired {c}\"), }} }}\n        Err(e) => io::println(\"refused\"),\n    }}").unwrap();
            }
            // The library client.
            1 if http_server => {
                let call = if rng.chance(2) {
                    String::from("http::get_async(url.as_str())")
                } else {
                    format!(
                        "http::post_async(url.as_str(), \"{}\", \"{}\")",
                        rng.pick(&TYPES),
                        word(rng, 30)
                    )
                };
                writeln!(body, "    let mut url: String = here(\"http://\", port);\n    url.push_str(\"/a{c}\");\n    match {call}.await {{ Ok(a) => {{ io::println(http::status(&a).to_string().as_str()); show(\"body\", http::response_body(&a).as_str()); }} Err(e) => io::println(\"failed\"), }}").unwrap();
            }
            _ => {
                let mut talk = String::new();
                if http_server {
                    let request = raw_request(rng);
                    talk.push_str(&write_all(
                        rng,
                        "s",
                        &request,
                        "net::write_str_async",
                        ".await",
                    ));
                    writeln!(talk, "    let mut more: bool = true;\n    while more {{ more = shown_line(\"w{c}\", net::read_line_async(&mut s).await); }};").unwrap();
                } else {
                    for _ in 0..1 + rng.below(3) {
                        let mut line = word(rng, 10);
                        line.push_str("\\n");
                        talk.push_str(&write_all(
                            rng,
                            "s",
                            &line,
                            "net::write_str_async",
                            ".await",
                        ));
                        if rng.chance(2) {
                            writeln!(talk, "    drop(shown_line(\"e{c}\", net::read_line_async(&mut s).await));").unwrap();
                        } else {
                            let n = bytes(&prefix) + bytes(&line) - 1;
                            writeln!(talk, "    shown_text(\"e{c}\", net::read_exact_async(&mut s, {n}usize).await);\n    drop(shown_line(\"nl\", net::read_line_async(&mut s).await));").unwrap();
                        }
                    }
                }
                writeln!(body, "    let addr: String = here(\"\", port);\n    match net::connect_async(addr.as_str()).await {{\n        Ok(conn) => {{\n    let mut s: TcpStream = conn;\n{talk}        }}\n        Err(e) => io::println(\"refused\"),\n    }}").unwrap();
            }
        }
        writeln!(items, "async fn client{b}_{c}(port: u16) -> i64 {ASYNC_EFFECTS} {{\n{body}    return {c};\n}}\n").unwrap();
        if rng.chance(3) {
            writeln!(calls, "            match task::timeout(600000000u64, client{b}_{c}(port)).await {{ Some(v) => io::println(v.to_string().as_str()), None => io::println(\"slow\"), }}").unwrap();
        } else {
            writeln!(
                calls,
                "            io::println(client{b}_{c}(port).await.to_string().as_str());"
            )
            .unwrap();
        }
    }
    writeln!(
        items,
        "async fn group{b}() -> () {ASYNC_EFFECTS} {{\n    match listen() {{\n        \
         Ok(listener) => {{\n            let port: u16 = net::local_port(&listener);\n            \
         task::spawn(serve{b}(listener));\n{calls}        }}\n        \
         Err(e) => io::println(\"listen failed\"),\n    }}\n}}\n"
    )
    .unwrap();
    format!("    task::block_on(group{b}());\n")
}

const FLAVOURS: [&str; 4] = ["single", "threads", "http", "tasks"];

fn program(seed: u64) -> (usize, String) {
    let mut rng = Rng(seed);
    let flavour = (seed % 4) as usize;
    let mut items = String::new();
    let mut main = String::new();
    for b in 0..1 + rng.below(3) {
        let call = match flavour {
            0 => single(&mut rng, b, &mut items),
            1 => threaded(&mut rng, b, &mut items),
            2 => http_threaded(&mut rng, b, &mut items),
            _ => tasks(&mut rng, b, &mut items),
        };
        main.push_str(&call);
        writeln!(main, "    io::println(\"block {b}\");").unwrap();
    }
    if rng.chance(8) {
        main.push_str(
            "    let e: Vec<i64> = Vec::new();\n    io::println(e[1].to_string().as_str());\n",
        );
    }
    let (uses, effects) = match flavour {
        0 => ("", "effects(io, net, alloc, panic)"),
        1 => (
            "use std::thread;\n",
            "effects(io, net, thread, alloc, panic)",
        ),
        2 => (
            "use std::http;\nuse std::thread;\n",
            "effects(io, net, thread, alloc, panic)",
        ),
        _ => (
            "use std::http;\nuse std::task;\n",
            "effects(io, net, async, alloc, nondet, panic)",
        ),
    };
    let answer = if flavour >= 2 { ANSWER } else { "" };
    (
        flavour,
        format!("{uses}{COMMON}{answer}\n{items}fn main() -> () {effects} {{\n{main}}}\n"),
    )
}

fn campaign(first: u64, count: u64) {
    let package = Package::new(&format!("net-{first}"));
    let mut ran: BTreeMap<&str, u32> = BTreeMap::new();
    let mut lines = 0usize;
    let mut refused = Vec::new();
    let mut divergences = Vec::new();
    for seed in first..first + count {
        let (flavour, src) = program(seed);
        let publication = package.publication(&src, &[]);
        assert!(
            publication.0 == 0 || publication.2.contains("panic"),
            "seed {seed}: the generator wrote a program that does not run:\n{}\n{src}",
            publication.2
        );
        *ran.entry(FLAVOURS[flavour]).or_default() += 1;
        lines += publication.1.lines().count();
        let ir = match compile_source(&src) {
            Ok(ir) => ir,
            Err(e) => {
                refused.push(format!("seed {seed}: {e:?}\n{src}"));
                continue;
            }
        };
        for (name, outcome, output) in in_process(&ir, seed % 7) {
            if let Some(d) = differs(name, &outcome, &output.stdout, &publication) {
                divergences.push(format!("seed {seed} {d}\n{src}"));
            }
        }
    }
    eprintln!(
        "random net: seeds {first}..{}, programs {ran:?}, {lines} stdout lines, {} refused by the IR, {} divergence(s)",
        first + count,
        refused.len(),
        divergences.len()
    );
    assert!(
        refused.is_empty(),
        "{} refused, first:\n{}",
        refused.len(),
        refused[0]
    );
    assert!(
        divergences.is_empty(),
        "{} divergence(s), first:\n{}",
        divergences.len(),
        divergences[0]
    );
}

#[test]
fn random_net_smoke() {
    campaign(0, 4);
}

#[test]
#[ignore = "long campaign; run explicitly"]
fn random_net_campaign() {
    let (first, count) = campaign_range("RAVUM_NET", 300);
    campaign(first, count);
}
