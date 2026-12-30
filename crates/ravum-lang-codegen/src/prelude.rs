//! Ravum runtime prelude, with optional UI queue support.
//!
//! OWNER: worker `codegen`. The prelude must compile with `rustc --edition 2021`
//! without external crates. It defines: panic hook and exit convention, print
//! helpers, argument/environment access, file helpers, `Error`, assertions and
//! the test runner support. It never exposes `unsafe` to generated user code —
//! and contains none at all.
//!
//! Semantics fixed by `docs/architecture/RAVUM-CORE-DESIGN.md` §3.8:
//! * run mode panic: `panic: <message>` on stderr, exit code `1`;
//! * `main -> Result<(), Error>`: `Err` prints `error: <message>`, exit code `1`;
//! * assertions report the Ravum `file:line` decided by the generator;
//! * every I/O error keeps the operating-system message (`std::io::Error`
//!   `Display`), never a bare code.
//!
//! The runtime performs no effect checking and no overflow instrumentation: the
//! checker decides effects and the CLI compiles with `-C overflow-checks=on`.

// Select whole source fragments at compiler build time. Both variants retain
// the socket and HTTP types used by signatures and the journal codecs.
macro_rules! omit {
    ($($source:expr),* $(,)?) => {
        ""
    };
}

macro_rules! runtime {
    ($network:ident) => {
        concat!(
    r##"// ---------------------------------------------------------------------------
// Ravum Core 1.0 runtime prelude (generated; do not edit by hand).
//
// Safe Rust only: no `unsafe`, no raw pointers, no `transmute`. Generated
// programs are compiled with `-C overflow-checks=on`; this runtime never
// weakens a check.
// ---------------------------------------------------------------------------

/// Mentions the type parameters `M` in a field of type `T`.
pub trait RvUse<M> {
    type Out;
}

impl<T, M> RvUse<M> for T {
    type Out = T;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub message: String,
}

impl Error {
    pub fn new(message: &str) -> Error {
        Error {
            message: message.to_string(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// Human-readable text of a panic payload (safe: no `unsafe`, no raw pointers).
fn rv_panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        // EXPR-3.2, core-machine §5: rustc words its own arithmetic panics
        // differently. A Ravum `panic(message)` carries a `String`, so these
        // never rewrite a program's message.
        match *text {
            "attempt to divide by zero" => "division by zero",
            "attempt to calculate the remainder with a divisor of zero" => "remainder by zero",
            "attempt to shift left with overflow" | "attempt to shift right with overflow" => {
                "shift out of range"
            }
            other => other,
        }
        .to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "panic".to_string()
    }
}

/// Stack of each thread that runs user code, on 64-bit hosts: deep recursion,
/// and the recursive `clone` and drop of a deep structure, need far more than
/// the platform default. Address space only: pages are committed as used.
const RV_STACK_BYTES: usize = if cfg!(target_pointer_width = "64") {
    256 << 20
} else {
    0
};

/// A thread with [`RV_STACK_BYTES`] of stack, or `None` where the target has no
/// such thread or the host refuses the reservation.
fn rv_deep_thread<T: Send + 'static>(
    name: &str,
    body: impl FnOnce() -> T + Send + 'static,
) -> Option<std::thread::JoinHandle<T>> {
    if RV_STACK_BYTES == 0 || cfg!(target_family = "wasm") {
        return None;
    }
    std::thread::Builder::new()
        .name(name.to_string())
        .stack_size(RV_STACK_BYTES)
        .spawn(body)
        .ok()
}

/// Run `entry` on a deep stack, else on the calling thread.
pub fn rv_run_main(entry: fn() -> std::process::ExitCode) -> std::process::ExitCode {
    // `--record` must leave a journal even if the program reads nothing. A
    // replay keeps reading it at the first event, where its errors belong.
    if std::env::var_os("RAVUM_DET_RECORD").is_some() {
        rv_rec::mode_kind();
    }
    match rv_deep_thread("main", entry) {
        Some(thread) => match thread.join() {
            Ok(code) => code,
            Err(payload) => std::panic::resume_unwind(payload),
        },
        None => entry(),
    }
}

/// Take the body out of `slot` and run it: one of the two threads of
/// `rv_spawn_deep` does, the other never starts.
fn rv_run_slot<T, F: FnOnce() -> T>(slot: &std::sync::Mutex<Option<F>>) -> T {
    let body = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
    match body {
        Some(body) => body(),
        None => std::process::abort(),
    }
}

/// `std::thread::spawn` with a deep stack where there is one.
fn rv_spawn_deep<T: Send + 'static>(
    body: impl FnOnce() -> T + Send + 'static,
) -> std::thread::JoinHandle<T> {
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(body)));
    let theirs = std::sync::Arc::clone(&slot);
    match rv_deep_thread("ravum-spawn", move || rv_run_slot(&theirs)) {
        Some(thread) => thread,
        None => std::thread::spawn(move || rv_run_slot(&slot)),
    }
}

/// Source lines of a run of generated items: where this constant is (the
/// line after them), their Ravum file, and pairs of numbers. The first pair is
/// the distance of the first marker to the constant and its source line; each
/// other one is the generated and the source lines since the previous marker.
pub type RvLines = (
    &'static std::panic::Location<'static>,
    &'static str,
    &'static str,
);

/// `file:line` of the Ravum operation generated at `at`. `None` in this
/// runtime, whose own panics name no line of the program.
fn rv_source_line(tables: &[RvLines], at: &std::panic::Location<'_>) -> Option<String> {
    let (end, file, lines) = tables
        .iter()
        .filter(|table| table.0.file() == at.file() && table.0.line() > at.line())
        .min_by_key(|table| table.0.line())?;
    let back = i64::from(end.line() - at.line());
    let mut numbers = lines.split(' ').map_while(|n| n.parse::<i64>().ok());
    let mut marker = numbers.next()?;
    let mut line = numbers.next()?;
    if back >= marker {
        return None;
    }
    while let (Some(gap), Some(step)) = (numbers.next(), numbers.next()) {
        marker -= gap;
        if back >= marker {
            break;
        }
        line += step;
    }
    Some(format!("{}:{}", file, line))
}

/// The message of a panic, then its source line on a second line.
fn rv_panic_report(lines: &[RvLines], info: &std::panic::PanicHookInfo<'_>) -> String {
    let text = rv_panic_text(info.payload());
    match info.location().and_then(|at| rv_source_line(lines, at)) {
        Some(line) => format!("{}{}{}", text, RV_PANIC_ARROW, line),
        None => text,
    }
}

const RV_PANIC_ARROW: &str = "\n  --> ";

/// Run-mode panic hook: `panic: <message>` on stderr, then exit code 1.
pub fn rv_install_panic_hook(lines: &'static [RvLines]) {
    std::panic::set_hook(Box::new(move |info| {
        eprintln!("panic: {}", rv_panic_report(lines, info));
        std::process::exit(1);
    }));
}

/// Test-mode panic hook: capture the message and let unwinding continue so the
/// generated runner can report the failure. Never exits the process.
pub fn rv_install_test_panic_hook(lines: &'static [RvLines]) {
    std::panic::set_hook(Box::new(move |info| {
        rv_keep_report(rv_panic_report(lines, info));
    }));
}

/// Set by the test runner only: `watch --reload` also catches panics, and keeps
/// waiting for and ignoring unjoined threads.
static RV_TESTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn rv_testing() -> bool {
    RV_TESTING.load(std::sync::atomic::Ordering::Relaxed)
}

/// WHY global: `join` carries the panic of another thread here, but only its
/// message; the hook ran on that thread and is the only one to know the line.
static RV_PANIC_REPORTS: std::sync::Mutex<Vec<(std::thread::ThreadId, String)>> =
    std::sync::Mutex::new(Vec::new());

fn rv_keep_report(report: String) {
    if let Ok(mut reports) = RV_PANIC_REPORTS.lock() {
        reports.push((std::thread::current().id(), report));
    }
}

/// The report of the panic that ended `thread`, removed. None in run mode.
fn rv_take_report(thread: std::thread::ThreadId) -> Option<String> {
    let mut reports = RV_PANIC_REPORTS.lock().ok()?;
    let found = reports.iter().rposition(|(owner, _)| *owner == thread)?;
    Some(reports.remove(found).1)
}

/// The report of the panic just caught on this thread.
fn rv_take_panic_report(payload: &(dyn std::any::Any + Send)) -> String {
    rv_take_report(std::thread::current().id()).unwrap_or_else(|| rv_panic_text(payload))
}

fn rv_print_test_panic(payload: &(dyn std::any::Any + Send)) {
    let report = rv_take_panic_report(payload);
    println!("    panicked: {}", report.replace(RV_PANIC_ARROW, "\n      --> "));
}

/// Run one generated test function; print `test <name> ... ok|FAILED`.
pub fn rv_test(name: &str, test: fn()) -> bool {
    RV_TESTING.store(true, std::sync::atomic::Ordering::Relaxed);
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::rv_ui_reset();
        let result = test();
        crate::rv_ui_finish();
        result
    }));
    match outcome {
        Ok(()) => {
            println!("test {} ... ok", name);
            true
        }
        Err(payload) => {
            println!("test {} ... FAILED", name);
            rv_print_test_panic(&*payload);
            false
        }
    }
}

/// Run one generated `test fn` that returns `Result<(), Error>`:
/// `Ok(())` succeeds, `Err(error)` fails with the error message, a panic fails.
pub fn rv_test_result(name: &str, test: fn() -> Result<(), Error>) -> bool {
    RV_TESTING.store(true, std::sync::atomic::Ordering::Relaxed);
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::rv_ui_reset();
        let result = test();
        crate::rv_ui_finish();
        result
    }));
    match outcome {
        Ok(Ok(())) => {
            println!("test {} ... ok", name);
            true
        }
        Ok(Err(error)) => {
            println!("test {} ... FAILED", name);
            println!("    error: {}", error.message);
            false
        }
        Err(payload) => {
            println!("test {} ... FAILED", name);
            rv_print_test_panic(&*payload);
            false
        }
    }
}

pub fn rv_println(text: &str) {
    println!("{}", text);
}

pub fn rv_print(text: &str) {
    print!("{}", text);
    let _ = std::io::Write::flush(&mut std::io::stdout());
}

pub fn rv_eprintln(text: &str) {
    eprintln!("{}", text);
}

pub fn rv_eprint(text: &str) {
    eprint!("{}", text);
    let _ = std::io::Write::flush(&mut std::io::stderr());
}

"##,
    include_str!("bounded_read.rs"),
    r##"pub fn rv_read_line() -> Result<String, Error> {
    rv_rec::call("io::read_line", &[], rv_read_line_real, rv_rec::enc_text, rv_rec::dec_text)
}

fn rv_read_line_real() -> Result<String, Error> {
    match rv_bounded_line(std::io::stdin().lock(), RV_STDIN_MAX_LINE) {
        Ok(Some(line)) => Ok(line),
        Ok(None) => Err(Error::new(RV_STDIN_END)),
        Err(error) => Err(Error::new(&format!("cannot read standard input: {}", error))),
    }
}

pub fn rv_args() -> Vec<String> {
    std::env::args_os()
        .map(|a| match a.into_string() {
            Ok(text) => text,
            Err(_) => panic!("non-UTF-8 argument"),
        })
        .collect()
}

pub fn rv_env_var(name: &str) -> Result<String, Error> {
    rv_rec::call("env::var", &[name], || rv_env_var_real(name), rv_rec::enc_text, rv_rec::dec_text)
}

fn rv_env_var_real(name: &str) -> Result<String, Error> {
    match std::env::var(name) {
        Ok(value) => Ok(value),
        Err(error) => Err(Error::new(&format!(
            "cannot read environment variable `{}`: {}",
            name, error
        ))),
    }
}

pub fn rv_fs_read_to_string(path: &str) -> Result<String, Error> {
    rv_rec::call(
        "fs::read_to_string",
        &[path],
        || rv_fs_read_to_string_real(path),
        rv_rec::enc_text,
        rv_rec::dec_text,
    )
}

fn rv_fs_read_to_string_real(path: &str) -> Result<String, Error> {
    match rv_bounded_file(path, RV_FILE_MAX_READ) {
        Ok(text) => Ok(text),
        Err(error) => Err(Error::new(&format!(
            "cannot read file `{}`: {}",
            path, error
        ))),
    }
}

pub fn rv_fs_write_string(path: &str, contents: &str) -> Result<(), Error> {
    // DET-12: replayed, the write is not performed; its arguments are checked.
    rv_rec::call(
        "fs::write_string",
        &[path, contents],
        || rv_fs_write_string_real(path, contents),
        rv_rec::enc_unit,
        rv_rec::dec_unit,
    )
}

fn rv_fs_write_string_real(path: &str, contents: &str) -> Result<(), Error> {
    match std::fs::write(path, contents) {
        Ok(()) => Ok(()),
        Err(error) => Err(Error::new(&format!(
            "cannot write file `{}`: {}",
            path, error
        ))),
    }
}

pub fn rv_fs_exists(path: &str) -> bool {
    rv_rec::call(
        "fs::exists",
        &[path],
        || std::path::Path::new(path).exists(),
        rv_rec::enc_bool,
        rv_rec::dec_bool,
    )
}

// --- I/O record and replay (RFC-DETERMINISTIC-PROFILE-1 DET-9..DET-15) ---
//
// Active only when `RAVUM_DET_RECORD=<file>` or `RAVUM_DET_REPLAY=<file>` is
// set (`ravum-lang run --profile det --record|--replay FILE`). Recording, each
// external call runs and appends `rank \t name \t digest(args) \t result` to
// the journal (`ravum-rvlog-2`: `rank \t thread \t name \t digest \t result`).
// A blocking `net`/`http` call releases the deterministic turn (DEC-1223-1);
// the point where its thread gets it back is journaled as `det::resume`.
// Replaying, no external call runs: the next event must have the same rank,
// thread, name and argument digest; anything else stops the program
// (`replay diverged at #n`), never a guessed value nor a real call
// (fail-closed).
mod rv_rec {
    use super::Error;
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};

    pub const VERSION: &str = "ravum-rvlog-2";
    const RESUME: &str = "det::resume";

    struct Event {
        thread: u64,
        name: String,
        digest: String,
        result: String,
    }

    enum Mode {
        Off,
        Record(Mutex<(std::fs::File, u64)>),
        Replay(Vec<Event>, Mutex<usize>),
    }

    static MODE: OnceLock<Mode> = OnceLock::new();

    /// FNV-1a 64 of the arguments, each followed by a 0 byte. Not a
    /// cryptographic digest: it detects a divergence, it does not authenticate.
    fn digest(args: &[&str]) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for arg in args {
            for b in arg.bytes().chain(std::iter::once(0u8)) {
                h ^= b as u64;
                h = ((h as u128 * 0x0100_0000_01b3u128) & 0xFFFF_FFFF_FFFF_FFFF) as u64;
            }
        }
        format!("{h:016x}")
    }

    fn escape(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '\t' => out.push_str("\\t"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                c => out.push(c),
            }
        }
        out
    }

    fn unescape(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => {}
            }
        }
        out
    }

    pub fn enc_text(value: &Result<String, Error>) -> String {
        match value {
            Ok(text) => format!("ok:{}", escape(text)),
            Err(error) => format!("err:{}", escape(&error.message)),
        }
    }

    pub fn dec_text(text: &str) -> Option<Result<String, Error>> {
        if let Some(rest) = text.strip_prefix("ok:") {
            Some(Ok(unescape(rest)))
        } else {
            text.strip_prefix("err:")
                .map(|rest| Err(Error::new(&unescape(rest))))
        }
    }

    pub fn enc_unit(value: &Result<(), Error>) -> String {
        match value {
            Ok(()) => "ok:".to_string(),
            Err(error) => format!("err:{}", escape(&error.message)),
        }
    }

    pub fn dec_unit(text: &str) -> Option<Result<(), Error>> {
        if text == "ok:" {
            Some(Ok(()))
        } else {
            text.strip_prefix("err:")
                .map(|rest| Err(Error::new(&unescape(rest))))
        }
    }

    fn enc_err(error: &Error) -> String {
        format!("err:{}", escape(&error.message))
    }

    fn dec_err<T>(text: &str) -> Option<Result<T, Error>> {
        text.strip_prefix("err:")
            .map(|rest| Err(Error::new(&unescape(rest))))
    }

    /// A replayed connection or listener: no socket (DET-10).
    pub fn enc_stream(value: &Result<super::TcpStream, Error>) -> String {
        match value {
            Ok(_) => "ok:".to_string(),
            Err(error) => enc_err(error),
        }
    }

    pub fn dec_stream(text: &str) -> Option<Result<super::TcpStream, Error>> {
        if text == "ok:" {
            Some(Ok(super::TcpStream { shared: None }))
        } else {
            dec_err(text)
        }
    }

    pub fn enc_listener(value: &Result<super::TcpListener, Error>) -> String {
        match value {
            Ok(_) => "ok:".to_string(),
            Err(error) => enc_err(error),
        }
    }

    pub fn dec_listener(text: &str) -> Option<Result<super::TcpListener, Error>> {
        if text == "ok:" {
            Some(Ok(super::TcpListener { inner: None }))
        } else {
            dec_err(text)
        }
    }

    pub fn enc_u16(value: &u16) -> String {
        value.to_string()
    }

    pub fn dec_u16(text: &str) -> Option<u16> {
        text.parse().ok()
    }

    pub fn enc_opt_text(value: &Result<Option<String>, Error>) -> String {
        match value {
            Ok(None) => "ok:none".to_string(),
            Ok(Some(text)) => format!("ok:some:{}", escape(text)),
            Err(error) => enc_err(error),
        }
    }

    pub fn dec_opt_text(text: &str) -> Option<Result<Option<String>, Error>> {
        if text == "ok:none" {
            Some(Ok(None))
        } else if let Some(rest) = text.strip_prefix("ok:some:") {
            Some(Ok(Some(unescape(rest))))
        } else {
            dec_err(text)
        }
    }

    /// Escaped fields never hold a raw tab (`escape`), so a tab separates them.
    pub fn enc_request(value: &Result<super::HttpRequest, Error>) -> String {
        match value {
            Ok(r) => {
                let mut out = format!("ok:{}\t{}\t{}", escape(&r.method), escape(&r.path), escape(&r.body));
                for (name, value) in &r.headers {
                    out.push('\t');
                    out.push_str(&escape(name));
                    out.push('\t');
                    out.push_str(&escape(value));
                }
                out
            }
            Err(error) => enc_err(error),
        }
    }

    pub fn dec_request(text: &str) -> Option<Result<super::HttpRequest, Error>> {
        let Some(rest) = text.strip_prefix("ok:") else {
            return dec_err(text);
        };
        let fields: Vec<String> = rest.split('\t').map(unescape).collect();
        if fields.len() < 3 || (fields.len() - 3) % 2 != 0 {
            return None;
        }
        let headers = fields[3..].chunks(2).map(|kv| (kv[0].clone(), kv[1].clone())).collect();
        Some(Ok(super::HttpRequest {
            method: fields[0].clone(),
            path: fields[1].clone(),
            body: fields[2].clone(),
            headers,
        }))
    }

    pub fn enc_response(value: &Result<super::HttpResponse, Error>) -> String {
        match value {
            Ok(r) => format!("ok:{}\t{}", r.status, escape(&r.body)),
            Err(error) => enc_err(error),
        }
    }

    pub fn dec_response(text: &str) -> Option<Result<super::HttpResponse, Error>> {
        let Some(rest) = text.strip_prefix("ok:") else {
            return dec_err(text);
        };
        let (status, body) = rest.split_once('\t')?;
        Some(Ok(super::HttpResponse {
            status: status.parse().ok()?,
            body: unescape(body),
        }))
    }

    pub fn enc_bool(value: &bool) -> String {
        value.to_string()
    }

    pub fn dec_bool(text: &str) -> Option<bool> {
        text.parse().ok()
    }

    fn fail(message: String) -> ! {
        panic!("{}", message)
    }

    fn mode() -> &'static Mode {
        MODE.get_or_init(|| {
            if let Ok(path) = std::env::var("RAVUM_DET_RECORD") {
                let mut file = match std::fs::File::create(&path) {
                    Ok(file) => file,
                    Err(error) => fail(format!("cannot create the journal `{path}`: {error}")),
                };
                let header = std::env::var("RAVUM_DET_HEADER").unwrap_or_default();
                if writeln!(file, "{header}").is_err() {
                    fail(format!("cannot write the journal `{path}`"));
                }
                return Mode::Record(Mutex::new((file, 0)));
            }
            if let Ok(path) = std::env::var("RAVUM_DET_REPLAY") {
                let text = match std::fs::read_to_string(&path) {
                    Ok(text) => text,
                    Err(error) => fail(format!("cannot read the journal `{path}`: {error}")),
                };
                let mut events = Vec::new();
                if text.lines().next().and_then(|h| h.split('\t').next()) != Some(VERSION) {
                    fail(format!("the journal `{path}` is not a {VERSION} journal"));
                }
                if !text.ends_with('\n') {
                    fail(format!("malformed journal `{path}`: its last line is truncated"));
                }
                for (index, line) in text.lines().enumerate().skip(1) {
                    let fields: Vec<&str> = line.splitn(5, '\t').collect();
                    let thread = fields.get(1).and_then(|t| t.parse::<u64>().ok());
                    match thread {
                        Some(thread) if fields.len() == 5 && fields[0] == (index - 1).to_string() => {
                            events.push(Event {
                                thread,
                                name: fields[2].to_string(),
                                digest: fields[3].to_string(),
                                result: fields[4].to_string(),
                            });
                        }
                        _ => fail(format!("malformed journal `{path}` at line {}", index + 1)),
                    }
                }
                return Mode::Replay(events, Mutex::new(0));
            }
            Mode::Off
        })
    }

    /// 0: off, 1: recording, 2: replaying.
    pub fn mode_kind() -> u8 {
        match mode() {
            Mode::Off => 0,
            Mode::Record(_) => 1,
            Mode::Replay(..) => 2,
        }
    }

    pub fn digest_of(args: &[&str]) -> String {
        digest(args)
    }

    /// Append one completed event of thread `thread` (recording only).
    fn append(thread: u64, name: &str, digest_text: &str, result: &str) {
        if let Mode::Record(state) = mode() {
            let mut guard = match state.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            let rank = guard.1;
            guard.1 += 1;
            let line = format!("{rank}\t{thread}\t{name}\t{digest_text}\t{result}");
            if writeln!(guard.0, "{line}").and_then(|_| guard.0.flush()).is_err() {
                fail("cannot append to the journal".to_string());
            }
        }
    }

    pub fn record(name: &str, digest_text: &str, result: &str) {
        append(super::rv_det::me(), name, digest_text, result);
    }

    /// Recording: `thread` got its blocking call's turn back before the
    /// scheduler decision number `step`.
    pub fn record_resume(thread: u64, step: u64) {
        append(thread, RESUME, &step.to_string(), "");
    }

    /// Replaying: consume the threads the journal resumes before decision `step`.
    pub fn take_resumes(step: u64) -> Vec<u64> {
        let mut threads = Vec::new();
        if let Mode::Replay(events, position) = mode() {
            let mut guard = match position.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            let step = step.to_string();
            while let Some(event) = events.get(*guard) {
                if event.name != RESUME || event.digest != step {
                    break;
                }
                threads.push(event.thread);
                *guard += 1;
            }
        }
        threads
    }

    /// Replaying: the journal cannot lead any thread further.
    pub fn stuck(why: &str) -> ! {
        let (rank, next) = match mode() {
            Mode::Replay(events, position) => {
                let rank = match position.lock() {
                    Ok(guard) => *guard,
                    Err(poisoned) => *poisoned.into_inner(),
                };
                let next = match events.get(rank) {
                    Some(event) => format!("the next event is {} of thread {}", event.name, event.thread),
                    None => "the journal has ended".to_string(),
                };
                (rank, next)
            }
            _ => (0, String::new()),
        };
        fail(format!("replay diverged at #{rank}: {why}; {next}"))
    }

    /// Replaying: if the next event is `name(digest)`, consume it and return
    /// its result; otherwise leave the journal untouched. The journal ended:
    /// divergence.
    pub fn take_if_next<T>(name: &str, digest_text: &str, dec: fn(&str) -> Option<T>) -> Option<T> {
        let Mode::Replay(events, position) = mode() else {
            return None;
        };
        let mut guard = match position.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let rank = *guard;
        let event = match events.get(rank) {
            Some(event) => event,
            None => {
                drop(guard);
                fail(format!(
                    "replay diverged at #{rank}: the journal has ended, got {name}({digest_text})"
                ))
            }
        };
        if event.thread != super::rv_det::me() || event.name != name || event.digest != digest_text {
            return None;
        }
        *guard += 1;
        drop(guard);
        match dec(&event.result) {
            Some(value) => Some(value),
            None => fail(format!("replay diverged at #{rank}: unreadable result")),
        }
    }

    /// A blocking `net`/`http` call: with several threads, it runs without the
    /// deterministic turn (another thread may have to satisfy it). Replaying,
    /// the thread waits for the journal to give the turn back.
    pub fn call_blocking<T>(
        name: &str,
        args: &[&str],
        real: impl FnOnce() -> T,
        enc: fn(&T) -> String,
        dec: fn(&str) -> Option<T>,
    ) -> T {
        match mode() {
            Mode::Off => real(),
            Mode::Record(_) => {
                let value = super::rv_det::blocking(real);
                record(name, &digest(args), &enc(&value));
                value
            }
            Mode::Replay(..) => {
                super::rv_det::blocking(|| ());
                call(name, args, real, enc, dec)
            }
        }
    }

    pub fn call<T>(
        name: &str,
        args: &[&str],
        real: impl FnOnce() -> T,
        enc: fn(&T) -> String,
        dec: fn(&str) -> Option<T>,
    ) -> T {
        match mode() {
            Mode::Off => real(),
            Mode::Record(_) => {
                let value = real();
                record(name, &digest(args), &enc(&value));
                value
            }
            Mode::Replay(events, position) => {
                let mut guard = match position.lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
                let rank = *guard;
                *guard += 1;
                drop(guard);
                let got = digest(args);
                let thread = super::rv_det::me();
                match events.get(rank) {
                    None => fail(format!(
                        "replay diverged at #{rank}: the journal has ended, got {name}({got})"
                    )),
                    Some(event) if event.thread != thread || event.name != name || event.digest != got => {
                        fail(format!(
                            "replay diverged at #{rank}: expected {}({}) of thread {}, got {name}({got}) of thread {thread}",
                            event.name, event.digest, event.thread
                        ))
                    }
                    Some(event) => match dec(&event.result) {
                        Some(value) => value,
                        None => fail(format!("replay diverged at #{rank}: unreadable result")),
                    },
                }
            }
        }
    }
}

"##,
    $network!(r##"// The `*_async` network functions under `--record`/`--replay` (DET-9..DET-11).
// Recording journals each result when its future completes, so the journal
// holds the completion order. Replaying never builds the real future: it stays
// pending until the next journal event is its own (same name and arguments),
// which reproduces that order; a future that waits too long for its turn means
// the run diverged, and the program stops (fail-closed, never a hang).
struct RvRecFuture<T> {
    name: &'static str,
    digest: String,
    inner: Option<Future<T>>,
    enc: fn(&T) -> String,
    dec: fn(&str) -> Option<T>,
    waits: u64,
}

const RV_REPLAY_MAX_WAITS: u64 = 1_000_000;

impl<T> std::future::Future for RvRecFuture<T> {
    type Output = T;
    fn poll(self: std::pin::Pin<&mut Self>, context: &mut std::task::Context<'_>) -> std::task::Poll<T> {
        let this = self.get_mut();
        // DET-4 (DEC-1223-1): only blocking calls are scheduling points. A
        // pending future keeps the turn, so with several threads it could wait
        // for a thread that never runs: refuse instead (DET-6).
        if rv_det::alive() > 1 {
            panic!("det: {} cannot be recorded or replayed while several threads run", this.name);
        }
        match this.inner.as_mut() {
            Some(inner) => match inner.as_mut().poll(context) {
                std::task::Poll::Ready(value) => {
                    rv_rec::record(this.name, &this.digest, &(this.enc)(&value));
                    std::task::Poll::Ready(value)
                }
                std::task::Poll::Pending => std::task::Poll::Pending,
            },
            None => match rv_rec::take_if_next(this.name, &this.digest, this.dec) {
                Some(value) => std::task::Poll::Ready(value),
                None => {
                    this.waits += 1;
                    if this.waits > RV_REPLAY_MAX_WAITS {
                        panic!(
                            "replay diverged: {}({}) never became the next journal event",
                            this.name, this.digest
                        );
                    }
                    rv_io_wait(context)
                }
            },
        }
    }
}

fn rv_rec_async<T: 'static>(
    name: &'static str,
    args: &[&str],
    make: impl FnOnce() -> Future<T>,
    enc: fn(&T) -> String,
    dec: fn(&str) -> Option<T>,
) -> Future<T> {
    match rv_rec::mode_kind() {
        0 => make(),
        kind => Box::pin(RvRecFuture {
            name,
            digest: rv_rec::digest_of(args),
            inner: if kind == 1 { Some(make()) } else { None },
            enc,
            dec,
            waits: 0,
        }),
    }
}

"##),
    r##"// The socket is shared (`Arc`) so that an `async` operation can own a handle to
// it without borrowing the Ravum value: the future is `'static`, the Ravum
// value stays usable, and buffered bytes are never lost between the blocking
// and the asynchronous functions (they read the same `BufReader`).
//
// Under `--replay` (DET-10) no socket is opened: a handle is `None` and every
// operation on it is served by the journal, so the socket is never touched.
pub struct TcpListener {
    inner: Option<std::sync::Arc<std::net::TcpListener>>,
}

type RvSharedStream = std::sync::Arc<std::sync::Mutex<std::io::BufReader<RvSocket>>>;

pub struct TcpStream {
    shared: Option<RvSharedStream>,
}

fn rv_stream(socket: std::net::TcpStream) -> TcpStream {
    TcpStream {
        shared: Some(std::sync::Arc::new(std::sync::Mutex::new(std::io::BufReader::new(RvSocket::new(
            socket,
        ))))),
    }
}

/// The real socket of a handle. A replayed handle has none; reaching this with
/// one is a defect of the journaling (every public operation is journaled),
/// never a silent real I/O (fail-closed).
fn rv_shared(stream: &TcpStream) -> RvSharedStream {
    match &stream.shared {
        Some(shared) => shared.clone(),
        None => panic!("replay: a replayed connection has no socket"),
    }
}

fn rv_listener(listener: &TcpListener) -> &std::sync::Arc<std::net::TcpListener> {
    match &listener.inner {
        Some(inner) => inner,
        None => panic!("replay: a replayed listener has no socket"),
    }
}

fn rv_reader(
    stream: &TcpStream,
) -> std::sync::MutexGuard<'_, std::io::BufReader<RvSocket>> {
    let shared = match &stream.shared {
        Some(shared) => shared,
        None => panic!("replay: a replayed connection has no socket"),
    };
    shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

"##,
    include_str!("deadline_socket.rs"),
    include_str!("http_types.rs"),
    "\n",
    $network!(r##"fn rv_net_error(what: &str, error: std::io::Error) -> Error {
    Error::new(&format!("{}: {}", what, error))
}

pub fn rv_net_listen(addr: &str) -> Result<TcpListener, Error> {
    rv_rec::call("net::listen", &[addr], || rv_net_listen_real(addr), rv_rec::enc_listener, rv_rec::dec_listener)
}

fn rv_net_listen_real(addr: &str) -> Result<TcpListener, Error> {
    match std::net::TcpListener::bind(addr) {
        Ok(inner) => Ok(TcpListener {
            inner: Some(std::sync::Arc::new(inner)),
        }),
        Err(error) => Err(rv_net_error(&format!("cannot listen on `{}`", addr), error)),
    }
}

pub fn rv_net_local_port(listener: &TcpListener) -> u16 {
    rv_rec::call("net::local_port", &[], || rv_net_local_port_real(listener), rv_rec::enc_u16, rv_rec::dec_u16)
}

fn rv_net_local_port_real(listener: &TcpListener) -> u16 {
    match rv_listener(listener).local_addr() {
        Ok(addr) => addr.port(),
        Err(_) => 0,
    }
}

pub fn rv_net_accept(listener: &TcpListener) -> Result<TcpStream, Error> {
    rv_rec::call_blocking("net::accept", &[], || rv_net_accept_real(listener), rv_rec::enc_stream, rv_rec::dec_stream)
}

fn rv_net_accept_real(listener: &TcpListener) -> Result<TcpStream, Error> {
    match rv_listener(listener).accept() {
        Ok((stream, _)) => Ok(rv_stream(stream)),
        Err(error) => Err(rv_net_error("cannot accept a connection", error)),
    }
}

pub fn rv_net_connect(addr: &str) -> Result<TcpStream, Error> {
    rv_rec::call_blocking("net::connect", &[addr], || rv_net_connect_real(addr), rv_rec::enc_stream, rv_rec::dec_stream)
}

fn rv_net_connect_real(addr: &str) -> Result<TcpStream, Error> {
    match std::net::TcpStream::connect(addr) {
        Ok(stream) => Ok(rv_stream(stream)),
        Err(error) => Err(rv_net_error(&format!("cannot connect to `{}`", addr), error)),
    }
}

pub fn rv_net_connect_timeout(addr: &str, millis: u64) -> Result<TcpStream, Error> {
    let millis_text = millis.to_string();
    rv_rec::call_blocking(
        "net::connect_timeout",
        &[addr, &millis_text],
        || rv_net_connect_timeout_real(addr, millis),
        rv_rec::enc_stream,
        rv_rec::dec_stream,
    )
}

fn rv_net_connect_timeout_real(addr: &str, millis: u64) -> Result<TcpStream, Error> {
    if millis == 0 {
        return Err(Error::new(RV_NET_ZERO_TIMEOUT));
    }
    match rv_connect_within(addr, std::time::Duration::from_millis(millis)) {
        Ok(stream) => Ok(rv_stream(stream)),
        Err(error) => Err(rv_net_error(&format!("cannot connect to `{}`", addr), error)),
    }
}

pub fn rv_net_set_timeout(stream: &mut TcpStream, millis: u64) -> Result<(), Error> {
    let millis_text = millis.to_string();
    rv_rec::call(
        "net::set_timeout",
        &[&millis_text],
        || {
            if millis == 0 {
                return Err(Error::new(RV_NET_ZERO_TIMEOUT));
            }
            rv_reader(stream)
                .get_mut()
                .set_limit(millis)
                .map_err(|error| rv_net_error("cannot set the timeout", error))
        },
        rv_rec::enc_unit,
        rv_rec::dec_unit,
    )
}

pub fn rv_net_read_line(stream: &mut TcpStream) -> Result<Option<String>, Error> {
    rv_rec::call_blocking("net::read_line", &[], || rv_net_read_line_real(stream), rv_rec::enc_opt_text, rv_rec::dec_opt_text)
}

fn rv_net_read_line_real(stream: &mut TcpStream) -> Result<Option<String>, Error> {
    use std::io::{BufRead, Read};
    let mut bytes = Vec::new();
    let mut reader = rv_reader(stream);
    if let Err(error) = reader.get_mut().begin() {
        return Err(rv_net_error("cannot read from the connection", error));
    }
    match (&mut *reader).take(RV_NET_MAX_READ as u64 + 1).read_until(b'\n', &mut bytes) {
        Ok(0) => Ok(None),
        Ok(_) if bytes.len() > RV_NET_MAX_READ && bytes.last() != Some(&b'\n') => {
            Err(Error::new(RV_NET_LINE_TOO_LONG))
        }
        Ok(_) => {
            if bytes.last() == Some(&b'\n') {
                bytes.pop();
                if bytes.last() == Some(&b'\r') {
                    bytes.pop();
                }
            }
            match String::from_utf8(bytes) {
                Ok(line) => Ok(Some(line)),
                Err(_) => Err(Error::new("received bytes are not valid UTF-8")),
            }
        }
        Err(error) => Err(rv_net_error("cannot read from the connection", error)),
    }
}

pub fn rv_net_read_exact(stream: &mut TcpStream, count: usize) -> Result<String, Error> {
    let count_text = count.to_string();
    rv_rec::call_blocking(
        "net::read_exact",
        &[&count_text],
        || rv_net_read_exact_real(stream, count),
        rv_rec::enc_text,
        rv_rec::dec_text,
    )
}

fn rv_net_read_exact_real(stream: &mut TcpStream, count: usize) -> Result<String, Error> {
    use std::io::Read;
    if count > RV_NET_MAX_READ {
        return Err(Error::new(RV_NET_COUNT_TOO_LARGE));
    }
    let mut bytes = vec![0u8; count];
    let mut reader = rv_reader(stream);
    match reader.get_mut().begin().and_then(|_| reader.read_exact(&mut bytes)) {
        Ok(()) => match String::from_utf8(bytes) {
            Ok(text) => Ok(text),
            Err(_) => Err(Error::new("received bytes are not valid UTF-8")),
        },
        Err(error) => Err(rv_net_error("cannot read from the connection", error)),
    }
}

pub fn rv_net_write_str(stream: &mut TcpStream, text: &str) -> Result<(), Error> {
    rv_rec::call_blocking("net::write_str", &[text], || rv_net_write_str_real(stream, text), rv_rec::enc_unit, rv_rec::dec_unit)
}

fn rv_net_write_str_real(stream: &mut TcpStream, text: &str) -> Result<(), Error> {
    use std::io::Write;
    let mut reader = rv_reader(stream);
    let socket = reader.get_mut();
    match socket.begin().and_then(|_| socket.write_all(text.as_bytes())).and_then(|_| socket.flush()) {
        Ok(()) => Ok(()),
        Err(error) => Err(rv_net_error("cannot write to the connection", error)),
    }
}

"##,
    include_str!("http_request.rs"),
    r##"pub fn rv_http_read_request(stream: &mut TcpStream) -> Result<HttpRequest, Error> {
    rv_rec::call_blocking("http::read_request", &[], || rv_http_read_request_real(stream), rv_rec::enc_request, rv_rec::dec_request)
}

fn rv_http_read_request_real(stream: &mut TcpStream) -> Result<HttpRequest, Error> {
    let mut reader = rv_reader(stream);
    if let Err(error) = reader.get_mut().begin() {
        return Err(rv_net_error("cannot read from the connection", error));
    }
    rv_http_parse_request(&mut *reader)
}

/// One complete response, then the connection is meant to close (HTTP-1.4).
pub fn rv_http_respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> Result<(), Error> {
    let status_text = status.to_string();
    rv_rec::call_blocking(
        "http::respond",
        &[&status_text, content_type, body],
        || {
            let text = rv_http_response_text(status, content_type, body)?;
            rv_net_write_str_real(stream, &text)
        },
        rv_rec::enc_unit,
        rv_rec::dec_unit,
    )
}

fn rv_http_connect(addr: &str) -> Result<TcpStream, Error> {
    match rv_connect_within(addr, RV_HTTP_TIMEOUT) {
        Ok(stream) => Ok(rv_stream(stream)),
        Err(error) => Err(rv_net_error(&format!("cannot connect to `{}`", addr), error)),
    }
}

pub fn rv_http_get(url: &str) -> Result<HttpResponse, Error> {
    rv_rec::call_blocking(
        "http::get",
        &[url],
        || rv_http_send(url, "GET", "text/plain", "", rv_http_connect),
        rv_rec::enc_response,
        rv_rec::dec_response,
    )
}

pub fn rv_http_post(url: &str, content_type: &str, body: &str) -> Result<HttpResponse, Error> {
    rv_rec::call_blocking(
        "http::post",
        &[url, content_type, body],
        || rv_http_send(url, "POST", content_type, body, rv_http_connect),
        rv_rec::enc_response,
        rv_rec::dec_response,
    )
}

"##),
    r##"/// A running thread (`std::thread`, RFC-E11-CONCURRENCY). Dropping a handle
/// that was not joined joins it: no thread outlives its handle (CONC-3.5).
pub struct JoinHandle<T> {
    inner: Option<std::thread::JoinHandle<T>>,
    /// Thread id under the deterministic scheduler (`rv_det`), if active.
    det_id: Option<u64>,
}

impl<T> Drop for JoinHandle<T> {
    fn drop(&mut self) {
        if let Some(handle) = self.inner.take() {
            // In a failing test, the panic may be why the thread never ends (a
            // `Sender` not yet dropped), so waiting here could hang the run.
            if rv_testing() && std::thread::panicking() {
                return;
            }
            rv_det::wait_finished(self.det_id);
            let thread = handle.thread().id();
            if let Err(payload) = handle.join() {
                // A panic nobody joined still fails the test (CONC-2.6).
                let report = rv_take_report(thread);
                if rv_testing() {
                    if let Some(report) = report {
                        rv_keep_report(report);
                    }
                    std::panic::resume_unwind(payload);
                }
            }
        }
    }
}

// --- Deterministic scheduler (RFC-DETERMINISTIC-PROFILE-1 DET-3..DET-6) ---
//
// Active only when the process is started with `RAVUM_DET_SEED=<u64>`
// (`ravum-lang run --profile det --seed N`). Then exactly one Ravum thread
// runs at a time; at each synchronisation point (`spawn`, `send`, `recv`,
// `join`, thread end) the next thread is drawn among the runnable ones by a
// SplitMix64 generator seeded with N. Same seed, same binary, same input:
// same interleaving, hence the same output. When no thread can run while
// some wait, the program stops: `panic: deadlock (det, seed=N)`. Under
// `--record`/`--replay`, a thread in a blocking network call leaves the turn
// and gets it back at the decision the journal records. Without the
// variable nothing changes (the functions below return at once).
mod rv_det {
    use std::cell::Cell;
    use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

    pub struct DetSched {
        state: Mutex<TurnState>,
        turn: Condvar,
    }

    /// The shared scheduler transitions plus the threads in a blocking call.
    struct TurnState {
        turns: Turns,
        /// Left the turn for a blocking call and not yet resumed.
        in_io: BTreeSet<u64>,
        /// Recording: their call returned; resumed at the next decision.
        returned: BTreeSet<u64>,
        /// Number of scheduler decisions taken.
        step: u64,
    }

    impl std::ops::Deref for TurnState {
        type Target = Turns;
        fn deref(&self) -> &Turns {
            &self.turns
        }
    }

    impl std::ops::DerefMut for TurnState {
        fn deref_mut(&mut self) -> &mut Turns {
            &mut self.turns
        }
    }

    /// `current` while every thread that could run is in a blocking call.
    const NOBODY: u64 = u64::MAX;

    impl TurnState {
        /// Make the threads whose call completed runnable again.
        fn resume_returned(&mut self) {
            let step = self.step;
            let threads: Vec<u64> = match super::rv_rec::mode_kind() {
                1 => {
                    let threads: Vec<u64> = std::mem::take(&mut self.returned).into_iter().collect();
                    for id in &threads {
                        super::rv_rec::record_resume(*id, step);
                    }
                    threads
                }
                2 => super::rv_rec::take_resumes(step),
                _ => return,
            };
            for id in threads {
                if !self.in_io.remove(&id) {
                    super::rv_rec::stuck("the journal resumes a thread that is not in a call");
                }
                self.turns.runnable.insert(id);
            }
        }
    }

    static SCHED: OnceLock<Option<DetSched>> = OnceLock::new();

    thread_local! {
        static ME: Cell<u64> = const { Cell::new(0) };
    }

    pub fn sched() -> Option<&'static DetSched> {
        SCHED
            .get_or_init(|| {
                let text = std::env::var("RAVUM_DET_SEED").ok()?;
                let seed: u64 = match text.parse() {
                    Ok(seed) => seed,
                    Err(_) => panic!("RAVUM_DET_SEED is not a u64: {text:?}"),
                };
                Some(DetSched {
                    state: Mutex::new(TurnState {
                        turns: Turns::new(seed),
                        in_io: BTreeSet::new(),
                        returned: BTreeSet::new(),
                        step: 0,
                    }),
                    turn: Condvar::new(),
                })
            })
            .as_ref()
    }

"##,
    include_str!("det_choice.rs"),
    include_str!("det_state.rs"),
    r##"    pub fn me() -> u64 {
        ME.with(|m| m.get())
    }

    impl DetSched {
        fn lock(&self) -> MutexGuard<'_, TurnState> {
            match self.state.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            }
        }

        pub fn clock_ms(&self) -> u128 {
            self.lock().clock_ms
        }

        pub fn advance_clock(&self, ms: u64) {
            let mut state = self.lock();
            state.clock_ms = state.clock_ms.saturating_add(u128::from(ms));
        }

        /// Choose the next thread; DET-6 when none can run but some wait.
        fn pick<'a>(&'a self, mut st: MutexGuard<'a, TurnState>) -> MutexGuard<'a, TurnState> {
            st.resume_returned();
            if !st.choose_turn() {
                if !st.in_io.is_empty() {
                    if super::rv_rec::mode_kind() == 2 {
                        drop(st);
                        super::rv_rec::stuck("no thread can run");
                    }
                    st.current = NOBODY;
                    return st;
                }
                if st.blocked.is_empty() {
                    return st;
                }
                let seed = st.seed;
                drop(st);
                panic!("deadlock (det, seed={seed})");
            }
            st.step += 1;
            self.turn.notify_all();
            st
        }

        fn wait_turn<'a>(&'a self, mut st: MutexGuard<'a, TurnState>, id: u64) {
            while st.current != id {
                st = match self.turn.wait(st) {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
            }
        }

        /// A synchronisation point: let the scheduler choose who runs next.
        pub fn switch(&self) {
            let id = me();
            let st = self.pick(self.lock());
            self.wait_turn(st, id);
        }

        /// Run `work` without the turn, then wait to be chosen again.
        fn outside_turn<T>(&self, work: impl FnOnce() -> T) -> T {
            let id = me();
            let mut st = self.lock();
            st.runnable.remove(&id);
            st.in_io.insert(id);
            drop(self.pick(st));
            let value = work();
            let mut st = self.lock();
            if super::rv_rec::mode_kind() == 1 {
                st.returned.insert(id);
                if st.current == NOBODY {
                    st = self.pick(st);
                }
            }
            self.wait_turn(st, id);
            value
        }

        fn alive(&self) -> u64 {
            let st = self.lock();
            st.next - st.finished.len() as u64
        }

        /// Wait for an event (a `send`, a sender dropped, a thread ended).
        pub fn block(&self) {
            let id = me();
            let mut st = self.lock();
            st.park(id);
            let st = self.pick(st);
            self.wait_turn(st, id);
        }

        /// Something a waiting thread may need happened: all of them retry.
        pub fn event(&self) {
            let mut st = self.lock();
            st.wake_all();
        }

        pub fn spawn_id(&self) -> u64 {
            self.lock().spawn()
        }

        /// First instruction of a spawned thread: wait to be chosen.
        pub fn enter(&self, id: u64) {
            ME.with(|m| m.set(id));
            let st = self.lock();
            self.wait_turn(st, id);
        }

        /// Last instruction of a spawned thread: leave and hand over.
        pub fn exit(&self) {
            let id = me();
            let mut st = self.lock();
            st.finish(id);
            drop(self.pick(st));
        }

        fn is_finished(&self, id: u64) -> bool {
            self.lock().finished.contains(&id)
        }
    }

    /// `join` and `JoinHandle` drop: wait, under the scheduler, until the
    /// thread has left it (its OS thread then only returns its value).
    pub fn wait_finished(id: Option<u64>) {
        if let (Some(s), Some(id)) = (sched(), id) {
            s.switch();
            while !s.is_finished(id) {
                s.block();
            }
        }
    }

    /// Threads not yet finished (1 without the scheduler).
    pub fn alive() -> u64 {
        sched().map_or(1, |s| s.alive())
    }

    /// A blocking call: with several threads it must not keep the turn.
    pub fn blocking<T>(work: impl FnOnce() -> T) -> T {
        match sched() {
            Some(s) if s.alive() > 1 => s.outside_turn(work),
            _ => work(),
        }
    }

    pub fn switch() {
        if let Some(s) = sched() {
            s.switch();
        }
    }

    pub fn event() {
        if let Some(s) = sched() {
            s.event();
        }
    }

    pub fn block() {
        if let Some(s) = sched() {
            s.block();
        }
    }
}

// --- Map<K, V> (RFC-UI-LANG-1 P3, STD-20) ---

/// The ordered map of the prelude. Its key types (integers, `bool`, `char`,
/// `String`) have Rust orders equal to the spec's total order (STD-20.2), so
/// iteration is in increasing key order, the same in both backends.
pub type Map<K, V> = std::collections::BTreeMap<K, V>;

// --- Arena<T> / Handle<T> (RFC-UI-LANG-2, STD-21) ---

/// STD-21.9: limits shared by both backends (a handle packs into 64 bits).
pub const RV_ARENA_ID_MAX: u32 = (1 << 20) - 1;
pub const RV_ARENA_SLOT_MAX: u32 = (1 << 20) - 1;
pub const RV_ARENA_GEN_MAX: u32 = (1 << 24) - 1;

static RV_ARENA_NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

#[track_caller]
fn rv_arena_new_id() -> u32 {
    let id = RV_ARENA_NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if id > RV_ARENA_ID_MAX {
        panic!("too many arenas in this run");
    }
    id
}

/// HDL-1: a copied value (arena, slot, generation); never a reference.
pub struct Handle<T> {
    arena: u32,
    slot: u32,
    generation: u32,
    _elem: std::marker::PhantomData<fn() -> T>,
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Handle<T> {}
impl<T> PartialEq for Handle<T> {
    fn eq(&self, o: &Self) -> bool {
        self.key() == o.key()
    }
}
impl<T> Eq for Handle<T> {}
/// HDL-9: a `Map` key, ordered by (arena, slot, generation).
impl<T> PartialOrd for Handle<T> {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl<T> Ord for Handle<T> {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.key().cmp(&o.key())
    }
}
impl<T> std::fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Handle({}, {}, {})", self.arena, self.slot, self.generation)
    }
}
impl<T> Handle<T> {
    fn key(&self) -> (u32, u32, u32) {
        (self.arena, self.slot, self.generation)
    }
}

pub struct Arena<T> {
    id: u32,
    /// (generation, element); a retired slot keeps `None` forever.
    slots: Vec<(u32, Option<T>)>,
    /// HDL-4: free slots, the smallest one is reused first.
    free: std::collections::BTreeSet<u32>,
    len: usize,
}

impl<T> Arena<T> {
    #[track_caller]
    pub fn new() -> Arena<T> {
        Arena { id: rv_arena_new_id(), slots: Vec::new(), free: std::collections::BTreeSet::new(), len: 0 }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    fn handle(&self, slot: u32) -> Handle<T> {
        Handle { arena: self.id, slot, generation: self.slots[slot as usize].0, _elem: std::marker::PhantomData }
    }
    #[track_caller]
    pub fn insert(&mut self, x: T) -> Handle<T> {
        let slot = match self.free.pop_first() {
            Some(s) => {
                self.slots[s as usize].1 = Some(x);
                s
            }
            None => {
                if self.slots.len() as u64 > RV_ARENA_SLOT_MAX as u64 {
                    panic!("arena is full");
                }
                self.slots.push((0, Some(x)));
                (self.slots.len() - 1) as u32
            }
        };
        self.len += 1;
        self.handle(slot)
    }
    /// HDL-2: a stale or foreign handle is never valid.
    fn live(&self, h: Handle<T>) -> Option<usize> {
        let i = h.slot as usize;
        (h.arena == self.id && i < self.slots.len() && self.slots[i].0 == h.generation && self.slots[i].1.is_some())
            .then_some(i)
    }
    pub fn contains(&self, h: Handle<T>) -> bool {
        self.live(h).is_some()
    }
    pub fn get(&self, h: Handle<T>) -> Option<&T> {
        self.live(h).and_then(|i| self.slots[i].1.as_ref())
    }
    pub fn get_mut(&mut self, h: Handle<T>) -> Option<&mut T> {
        self.live(h).and_then(move |i| self.slots[i].1.as_mut())
    }
    /// HDL-3: the generation goes up; a slot at the last generation is
    /// retired and never reused.
    pub fn remove(&mut self, h: Handle<T>) -> Option<T> {
        let i = self.live(h)?;
        let x = self.slots[i].1.take();
        self.len -= 1;
        if self.slots[i].0 < RV_ARENA_GEN_MAX {
            self.slots[i].0 += 1;
            if self.slots[i].0 < RV_ARENA_GEN_MAX {
                self.free.insert(i as u32);
            }
        }
        x
    }
}

// Generated structs derive `Debug` and `PartialEq`; Ravum itself has no
// `==` on an arena (STD-21.8), so this equality is never reachable from a
// Ravum program.
impl<T: std::fmt::Debug> std::fmt::Debug for Arena<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Arena").field("id", &self.id).field("slots", &self.slots).finish()
    }
}
impl<T: PartialEq> PartialEq for Arena<T> {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id && self.slots == o.slots
    }
}

/// HDL-7: a clone keeps slots and generations but gets a new identifier:
/// handles of the original are foreign to it.
impl<T: Clone> Clone for Arena<T> {
    fn clone(&self) -> Self {
        Arena { id: rv_arena_new_id(), slots: self.slots.clone(), free: self.free.clone(), len: self.len }
    }
}

/// HDL-5: iteration in increasing slot order.
impl<'a, T> IntoIterator for &'a Arena<T> {
    type Item = (Handle<T>, &'a T);
    type IntoIter = Box<dyn Iterator<Item = (Handle<T>, &'a T)> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        let id = self.id;
        Box::new(self.slots.iter().enumerate().filter_map(move |(i, (g, x))| {
            x.as_ref().map(|x| (Handle { arena: id, slot: i as u32, generation: *g, _elem: std::marker::PhantomData }, x))
        }))
    }
}

impl<'a, T> IntoIterator for &'a mut Arena<T> {
    type Item = (Handle<T>, &'a mut T);
    type IntoIter = Box<dyn Iterator<Item = (Handle<T>, &'a mut T)> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        let id = self.id;
        Box::new(self.slots.iter_mut().enumerate().filter_map(move |(i, (g, x))| {
            let g = *g;
            x.as_mut().map(|x| (Handle { arena: id, slot: i as u32, generation: g, _elem: std::marker::PhantomData }, x))
        }))
    }
}

// --- Text primitives (RFC-UI-LANG-1 P4, STD-9.13..STD-9.19, STD-7.7) ---

#[track_caller]
pub fn rv_text_split(s: &str, sep: &str) -> Vec<String> {
    if sep.is_empty() {
        panic!("empty separator");
    }
    s.split(sep).map(String::from).collect()
}

pub fn rv_text_strip_prefix(s: &str, prefix: &str) -> Option<String> {
    s.strip_prefix(prefix).map(String::from)
}

pub fn rv_text_strip_suffix(s: &str, suffix: &str) -> Option<String> {
    s.strip_suffix(suffix).map(String::from)
}

#[track_caller]
pub fn rv_text_substring(s: &str, start: usize, end: usize) -> String {
    if start > end || end > s.len() {
        panic!("substring out of range");
    }
    if !s.is_char_boundary(start) || !s.is_char_boundary(end) {
        panic!("substring not on a char boundary");
    }
    s[start..end].to_string()
}

pub fn rv_text_chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

pub fn rv_text_join(parts: &Vec<String>, sep: &str) -> String {
    parts.join(sep)
}

// --- std::task: single-threaded FIFO executor (RFC-E11-CONCURRENCY phase 2) ---

/// Value of a call to an `async fn`: a boxed future, polled by `task::block_on`.
pub type Future<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T>>>;

struct RvNoopWake;

impl std::task::Wake for RvNoopWake {
    fn wake(self: std::sync::Arc<Self>) {}
}

thread_local! {
    /// One FIFO queue of spawned tasks per running `block_on` (innermost last).
    static RV_TASKS: std::cell::RefCell<Vec<std::collections::VecDeque<Future<()>>>> =
        std::cell::RefCell::new(Vec::new());
}

/// Run `main` to completion, then every task it spawned (CONC-6.2): each round
/// polls `main` first, then each ready task once, in spawn order. The order
/// depends only on the program, never on timing.
pub fn rv_task_block_on<T>(main: Future<T>) -> T {
    let waker = std::task::Waker::from(std::sync::Arc::new(RvNoopWake));
    let mut context = std::task::Context::from_waker(&waker);
    RV_TASKS.with(|tasks| tasks.borrow_mut().push(std::collections::VecDeque::new()));
    let mut main = main;
    let mut result: Option<T> = None;
    // A nested `block_on` keeps its own waits: the round around it still
    // waited for what it waited for.
    let outer_waiting = RV_IO_WAITING.with(|flag| flag.get());
    loop {
        let mut progressed = false;
        RV_IO_WAITING.with(|flag| flag.set(false));
        if result.is_none() {
            if let std::task::Poll::Ready(value) = main.as_mut().poll(&mut context) {
                result = Some(value);
                progressed = true;
            }
        }
        let pending = RV_TASKS.with(|tasks| tasks.borrow().last().map_or(0, |q| q.len()));
        for _ in 0..pending {
            let next = RV_TASKS.with(|tasks| tasks.borrow_mut().last_mut().and_then(|q| q.pop_front()));
            if let Some(mut task) = next {
                let pending = task.as_mut().poll(&mut context).is_pending();
                progressed |= !pending;
                if pending {
                    RV_TASKS.with(|tasks| {
                        if let Some(queue) = tasks.borrow_mut().last_mut() {
                            queue.push_back(task);
                        }
                    });
                }
            }
        }
        // Yield to the clock when a socket or a timer is still pending.
        // Deterministic runs advance scheduler time without a wall-clock wait.
        if !progressed && RV_IO_WAITING.with(|flag| flag.get()) {
            if let Some(scheduler) = rv_det::sched() {
                scheduler.advance_clock(1);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        let idle = RV_TASKS.with(|tasks| tasks.borrow().last().map_or(true, |q| q.is_empty()));
        if idle {
            if let Some(value) = result.take() {
                RV_TASKS.with(|tasks| {
                    tasks.borrow_mut().pop();
                });
                RV_IO_WAITING.with(|flag| flag.set(outer_waiting));
                return value;
            }
        }
    }
}

/// Queue a task on the innermost running `task::block_on`.
#[track_caller]
pub fn rv_task_spawn(task: Future<()>) {
    let queued = RV_TASKS.with(|tasks| match tasks.borrow_mut().last_mut() {
        Some(queue) => {
            queue.push_back(task);
            true
        }
        None => false,
    });
    if !queued {
        panic!("task::spawn outside task::block_on");
    }
}

struct RvYield(bool);

impl std::future::Future for RvYield {
    type Output = ();
    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        if self.0 {
            std::task::Poll::Ready(())
        } else {
            self.0 = true;
            context.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    }
}

thread_local! {
    /// Set by an I/O future that returned `Pending` because the socket was not
    /// ready; read by the executor to decide whether a round may sleep.
    static RV_IO_WAITING: std::cell::Cell<bool> = std::cell::Cell::new(false);
}

fn rv_io_wait<T>(context: &mut std::task::Context<'_>) -> std::task::Poll<T> {
    RV_IO_WAITING.with(|flag| flag.set(true));
    context.waker().wake_by_ref();
    std::task::Poll::Pending
}

enum RvDeadlineStart {
    Real(std::time::Instant),
    Virtual(&'static rv_det::DetSched, u128),
}

impl RvDeadlineStart {
    fn now() -> Self {
        match rv_det::sched() {
            Some(scheduler) => Self::Virtual(scheduler, scheduler.clock_ms()),
            None => Self::Real(std::time::Instant::now()),
        }
    }

    fn expired(&self, ms: u64) -> bool {
        match self {
            Self::Real(start) => start.elapsed() >= std::time::Duration::from_millis(ms),
            Self::Virtual(scheduler, start) => scheduler.clock_ms() - *start >= u128::from(ms),
        }
    }
}

pub fn rv_task_timeout<T: 'static>(ms: u64, task: Future<T>) -> Future<Option<T>> {
    use std::task::Poll;
    let mut start = None;
    let mut task = Some(task);
    Box::pin(std::future::poll_fn(move |context| {
        let start = start.get_or_insert_with(RvDeadlineStart::now);
        if ms != 0 && start.expired(ms) {
            task = None;
            return Poll::Ready(None);
        }
        let value = match task.as_mut() {
            Some(future) => future.as_mut().poll(context),
            None => return Poll::Ready(None),
        };
        match value {
            Poll::Ready(value) => {
                task = None;
                Poll::Ready((ms == 0 || !start.expired(ms)).then_some(value))
            }
            Poll::Pending if ms == 0 || start.expired(ms) => {
                task = None;
                Poll::Ready(None)
            }
            Poll::Pending => rv_io_wait(context),
        }
    }))
}

"##,
    $network!(r##"fn rv_would_block(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::WouldBlock
}

fn rv_line_text(mut bytes: Vec<u8>) -> Result<Option<String>, Error> {
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    match String::from_utf8(bytes) {
        Ok(line) => Ok(Some(line)),
        Err(_) => Err(Error::new("received bytes are not valid UTF-8")),
    }
}

struct RvAccept {
    listener: std::sync::Arc<std::net::TcpListener>,
}

impl std::future::Future for RvAccept {
    type Output = Result<TcpStream, Error>;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        if let Err(error) = self.listener.set_nonblocking(true) {
            return std::task::Poll::Ready(Err(rv_net_error("cannot accept a connection", error)));
        }
        let accepted = self.listener.accept();
        let _ = self.listener.set_nonblocking(false);
        match accepted {
            Ok((socket, _)) => {
                // Some systems hand out the accepted socket non-blocking.
                let _ = socket.set_nonblocking(false);
                std::task::Poll::Ready(Ok(rv_stream(socket)))
            }
            Err(error) if rv_would_block(&error) => rv_io_wait(context),
            Err(error) => {
                std::task::Poll::Ready(Err(rv_net_error("cannot accept a connection", error)))
            }
        }
    }
}

/// `net::accept_async`: a connection, without blocking the other tasks.
pub fn rv_net_accept_async(listener: &TcpListener) -> Future<Result<TcpStream, Error>> {
    rv_rec_async("net::accept_async", &[], || rv_net_accept_async_real(listener), rv_rec::enc_stream, rv_rec::dec_stream)
}

fn rv_net_accept_async_real(listener: &TcpListener) -> Future<Result<TcpStream, Error>> {
    Box::pin(RvAccept {
        listener: rv_listener(listener).clone(),
    })
}

/// `net::connect_async`: the connection itself is established on the first
/// poll, blocking (no non-blocking `connect` in `std`); reads and writes on the
/// stream never block the executor.
pub fn rv_net_connect_async(addr: &str) -> Future<Result<TcpStream, Error>> {
    rv_rec_async("net::connect_async", &[addr], || rv_net_connect_async_real(addr), rv_rec::enc_stream, rv_rec::dec_stream)
}

/// `net::connect_timeout_async`: `connect_async` that gives up at its deadline.
pub fn rv_net_connect_timeout_async(addr: &str, millis: u64) -> Future<Result<TcpStream, Error>> {
    let millis_text = millis.to_string();
    rv_rec_async(
        "net::connect_timeout_async",
        &[addr, &millis_text],
        || rv_net_connect_timeout_async_real(addr, millis),
        rv_rec::enc_stream,
        rv_rec::dec_stream,
    )
}

fn rv_net_connect_timeout_async_real(addr: &str, millis: u64) -> Future<Result<TcpStream, Error>> {
    if millis == 0 {
        return Box::pin(async { Err(Error::new(RV_NET_ZERO_TIMEOUT)) });
    }
    rv_connect_future(addr, std::time::Instant::now().checked_add(std::time::Duration::from_millis(millis)))
}

/// ANET-1 (amended, V2): the connection is established on a short-lived helper
/// thread, so the executor never blocks while the system connects; the future
/// polls the helper's result. If the future is dropped first (`timeout`), the
/// helper finishes alone and its socket is closed. No primitive is shared with
/// Ravum code: the helper owns only the address and a result slot.
struct RvConnect {
    slot: std::sync::Arc<std::sync::Mutex<Option<std::io::Result<std::net::TcpStream>>>>,
    addr: String,
    deadline: Option<std::time::Instant>,
}

impl std::future::Future for RvConnect {
    type Output = Result<TcpStream, Error>;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let this = self.get_mut();
        if this.deadline.is_some_and(|end| std::time::Instant::now() >= end) {
            return std::task::Poll::Ready(Err(rv_net_error(
                &format!("cannot connect to `{}`", this.addr),
                rv_timed_out(),
            )));
        }
        let done = match this.slot.lock() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        match done {
            Some(Ok(socket)) => std::task::Poll::Ready(Ok(rv_stream(socket))),
            Some(Err(error)) => std::task::Poll::Ready(Err(rv_net_error(
                &format!("cannot connect to `{}`", this.addr),
                error,
            ))),
            None => rv_io_wait(context),
        }
    }
}

/// A blocking operation run on a runtime helper thread (V2-N2); the future
/// polls its result slot and never blocks the executor.
struct RvHelper<T> {
    slot: std::sync::Arc<std::sync::Mutex<Option<T>>>,
}

impl<T> std::future::Future for RvHelper<T> {
    type Output = T;
    fn poll(self: std::pin::Pin<&mut Self>, context: &mut std::task::Context<'_>) -> std::task::Poll<T> {
        let done = match self.slot.lock() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        match done {
            Some(value) => std::task::Poll::Ready(value),
            None => rv_io_wait(context),
        }
    }
}

fn rv_on_helper(
    work: impl FnOnce() -> Result<HttpResponse, Error> + Send + 'static,
) -> Future<Result<HttpResponse, Error>> {
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
    let helper_slot = slot.clone();
    let spawned = std::thread::Builder::new().name("ravum-http".to_string()).spawn(move || {
        let result = work();
        match helper_slot.lock() {
            Ok(mut guard) => *guard = Some(result),
            Err(poisoned) => *poisoned.into_inner() = Some(result),
        }
    });
    match spawned {
        Ok(_) => Box::pin(RvHelper { slot }),
        Err(error) => {
            let error = rv_net_error("cannot start the HTTP helper", error);
            Box::pin(async move { Err(error) })
        }
    }
}

/// `http::get_async` / `post_async` (ANET-2): same request, limits and errors
/// as `get`/`post`, without blocking the other tasks.
pub fn rv_http_get_async(url: &str) -> Future<Result<HttpResponse, Error>> {
    rv_rec_async("http::get_async", &[url], || {
        let url = url.to_string();
        rv_on_helper(move || rv_http_send(&url, "GET", "text/plain", "", rv_http_connect))
    }, rv_rec::enc_response, rv_rec::dec_response)
}

pub fn rv_http_post_async(url: &str, content_type: &str, body: &str) -> Future<Result<HttpResponse, Error>> {
    rv_rec_async("http::post_async", &[url, content_type, body], || {
        let (url, content_type, body) = (url.to_string(), content_type.to_string(), body.to_string());
        rv_on_helper(move || rv_http_send(&url, "POST", &content_type, &body, rv_http_connect))
    }, rv_rec::enc_response, rv_rec::dec_response)
}

fn rv_net_connect_async_real(addr: &str) -> Future<Result<TcpStream, Error>> {
    rv_connect_future(addr, None)
}

fn rv_connect_future(addr: &str, deadline: Option<std::time::Instant>) -> Future<Result<TcpStream, Error>> {
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
    let helper_slot = slot.clone();
    let target = addr.to_string();
    let spawned = std::thread::Builder::new()
        .name("ravum-connect".to_string())
        .spawn(move || {
            let result = std::net::TcpStream::connect(&target);
            match helper_slot.lock() {
                Ok(mut guard) => *guard = Some(result),
                Err(poisoned) => *poisoned.into_inner() = Some(result),
            }
        });
    match spawned {
        Ok(_) => Box::pin(RvConnect { slot, addr: addr.to_string(), deadline }),
        Err(error) => {
            let error = rv_net_error("cannot start the connection helper", error);
            Box::pin(async move { Err(error) })
        }
    }
}

fn rv_poll_stream<T>(
    shared: &RvSharedStream,
    context: &mut std::task::Context<'_>,
    operation: &str,
    deadline: &mut Option<Option<std::time::Instant>>,
    poll: impl FnOnce(&mut std::io::BufReader<RvSocket>, &mut std::task::Context<'_>)
        -> std::task::Poll<Result<T, Error>>,
) -> std::task::Poll<Result<T, Error>> {
    let mut reader = match shared.try_lock() {
        Ok(reader) => reader,
        Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return rv_io_wait(context),
    };
    let socket = reader.get_mut();
    if let Err(error) = socket.resume(deadline).and_then(|_| socket.set_polling(true)) {
        return std::task::Poll::Ready(Err(rv_net_error(operation, error)));
    }
    let result = poll(&mut reader, context);
    if let Err(error) = reader.get_mut().set_polling(false) {
        return std::task::Poll::Ready(Err(rv_net_error("cannot restore blocking mode", error)));
    }
    result
}

struct RvReadLine {
    deadline: Option<Option<std::time::Instant>>,
    shared: RvSharedStream,
    partial: Vec<u8>,
    http: bool,
}

impl std::future::Future for RvReadLine {
    type Output = Result<Option<String>, Error>;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        use std::io::BufRead;
        use std::task::Poll;
        let this = self.get_mut();
        let shared = &this.shared;
        let partial = &mut this.partial;
        let http = this.http;
        let max = if http { RV_HTTP_MAX_LINE as usize } else { RV_NET_MAX_READ };
        rv_poll_stream(shared, context, "cannot read from the connection", &mut this.deadline, |reader, context| {
            loop {
                let (used, finished) = match reader.fill_buf() {
                    Ok(buffer) if buffer.is_empty() => (0, true),
                    Ok(buffer) => {
                        let limit = max + 1 - partial.len();
                        let buffer = &buffer[..buffer.len().min(limit)];
                        let newline = buffer.iter().position(|b| *b == b'\n');
                        let used = newline.map_or(buffer.len(), |index| index + 1);
                        partial.extend_from_slice(&buffer[..used]);
                        (used, newline.is_some() || partial.len() > max)
                    }
                    Err(error) if rv_would_block(&error) => return rv_io_wait(context),
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(error) => return Poll::Ready(Err(rv_net_error("cannot read from the connection", error))),
                };
                reader.consume(used);
                if finished {
                    let bytes = std::mem::take(partial);
                    return Poll::Ready(if http {
                        rv_http_line_text(bytes)
                    } else if bytes.is_empty() {
                        Ok(None)
                    } else if bytes.len() > max && bytes.last() != Some(&b'\n') {
                        Err(Error::new(RV_NET_LINE_TOO_LONG))
                    } else {
                        rv_line_text(bytes)
                    });
                }
            }
        })
    }
}

/// The next line or `None` at end of stream.
pub fn rv_net_read_line_async(stream: &mut TcpStream) -> Future<Result<Option<String>, Error>> {
    rv_rec_async("net::read_line_async", &[], || rv_net_read_line_async_real(stream), rv_rec::enc_opt_text, rv_rec::dec_opt_text)
}

fn rv_net_read_line_async_real(stream: &mut TcpStream) -> Future<Result<Option<String>, Error>> {
    Box::pin(RvReadLine { deadline: None, shared: rv_shared(stream), partial: Vec::new(), http: false })
}

struct RvReadExact {
    deadline: Option<Option<std::time::Instant>>,
    shared: RvSharedStream,
    partial: Vec<u8>,
    count: usize,
    operation: &'static str,
}

impl std::future::Future for RvReadExact {
    type Output = Result<Vec<u8>, Error>;

    fn poll(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        use std::io::Read;
        use std::task::Poll;
        let this = self.get_mut();
        let operation = this.operation;
        if this.partial.len() == this.count {
            return Poll::Ready(Ok(std::mem::take(&mut this.partial)));
        }
        rv_poll_stream(&this.shared, context, operation, &mut this.deadline, |reader, context| {
            let mut buffer = [0u8; 8192];
            let count = buffer.len().min(this.count - this.partial.len());
            match reader.read(&mut buffer[..count]) {
                Ok(0) => Poll::Ready(Err(rv_net_error(operation, std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof, "failed to fill whole buffer",
                )))),
                Ok(read) => {
                    this.partial.extend_from_slice(&buffer[..read]);
                    if this.partial.len() == this.count {
                        Poll::Ready(Ok(std::mem::take(&mut this.partial)))
                    } else {
                        context.waker().wake_by_ref();
                        Poll::Pending
                    }
                }
                Err(error) if rv_would_block(&error) => rv_io_wait(context),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                    context.waker().wake_by_ref();
                    Poll::Pending
                }
                Err(error) => Poll::Ready(Err(rv_net_error(operation, error))),
            }
        })
    }
}

pub fn rv_net_read_exact_async(stream: &mut TcpStream, count: usize) -> Future<Result<String, Error>> {
    rv_rec_async("net::read_exact_async", &[&count.to_string()], || rv_net_read_exact_async_real(stream, count), rv_rec::enc_text, rv_rec::dec_text)
}

fn rv_net_read_exact_async_real(stream: &mut TcpStream, count: usize) -> Future<Result<String, Error>> {
    if count > RV_NET_MAX_READ {
        return Box::pin(async { Err(Error::new(RV_NET_COUNT_TOO_LARGE)) });
    }
    let read = RvReadExact {
        deadline: None,
        shared: rv_shared(stream), count, partial: Vec::new(),
        operation: "cannot read from the connection",
    };
    Box::pin(async move {
        String::from_utf8(read.await?).map_err(|_| Error::new("received bytes are not valid UTF-8"))
    })
}

pub fn rv_http_read_request_async(stream: &mut TcpStream) -> Future<Result<HttpRequest, Error>> {
    rv_rec_async("http::read_request_async", &[], || rv_http_read_request_async_real(stream), rv_rec::enc_request, rv_rec::dec_request)
}

fn rv_http_read_request_async_real(stream: &mut TcpStream) -> Future<Result<HttpRequest, Error>> {
    let shared = rv_shared(stream);
    Box::pin(async move {
        // One limit for the whole request, started by the first poll.
        let deadline = Some(shared.lock().unwrap_or_else(|p| p.into_inner()).get_ref().end_from_now());
        let next_line = || RvReadLine { deadline, shared: shared.clone(), partial: Vec::new(), http: true };
        let line = next_line().await?.ok_or_else(|| Error::new("http: connection closed before a request"))?;
        let (method, path) = rv_http_request_line(&line)?;
        let mut headers = Vec::new();
        loop {
            let line = next_line().await?.ok_or_else(|| Error::new("http: connection closed inside the headers"))?;
            if line.is_empty() {
                break;
            }
            rv_http_push_header(&mut headers, &line)?;
        }
        let count = rv_http_body_length(&headers)?.unwrap_or(0);
        let bytes = RvReadExact { deadline, shared, count, partial: Vec::new(), operation: "cannot read the body" }.await?;
        let body = rv_http_body_text(bytes)?;
        Ok(HttpRequest { method, path, headers, body })
    })
}

struct RvWrite {
    deadline: Option<Option<std::time::Instant>>,
    shared: RvSharedStream,
    data: Vec<u8>,
    written: usize,
}

impl std::future::Future for RvWrite {
    type Output = Result<(), Error>;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        use std::io::Write;
        let this = self.get_mut();
        rv_poll_stream(&this.shared, context, "cannot write to the connection", &mut this.deadline, |reader, context| {
            let socket = reader.get_mut();
            if this.written == this.data.len() {
                return match socket.flush() {
                    Ok(()) => std::task::Poll::Ready(Ok(())),
                    Err(error) if rv_would_block(&error) => rv_io_wait(context),
                    Err(error) => std::task::Poll::Ready(Err(rv_net_error(
                        "cannot write to the connection",
                        error,
                    ))),
                };
            }
            let end = this.data.len().min(this.written.saturating_add(8192));
            match socket.write(&this.data[this.written..end]) {
                Ok(0) => {
                    std::task::Poll::Ready(Err(Error::new(
                        "cannot write to the connection: closed",
                    )))
                }
                Ok(count) => {
                    this.written += count;
                    context.waker().wake_by_ref();
                    std::task::Poll::Pending
                }
                Err(error) if rv_would_block(&error) => rv_io_wait(context),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                    context.waker().wake_by_ref();
                    std::task::Poll::Pending
                }
                Err(error) => {
                    std::task::Poll::Ready(Err(rv_net_error(
                        "cannot write to the connection",
                        error,
                    )))
                }
            }
        })
    }
}

/// `http::respond_async` (ANET-2): the response of `respond`, written without
/// blocking the other tasks.
pub fn rv_http_respond_async(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> Future<Result<(), Error>> {
    rv_rec_async(
        "http::respond_async",
        &[&status.to_string(), content_type, body],
        || rv_http_respond_async_real(stream, status, content_type, body),
        rv_rec::enc_unit,
        rv_rec::dec_unit,
    )
}

fn rv_http_respond_async_real(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> Future<Result<(), Error>> {
    match rv_http_response_text(status, content_type, body) {
        Ok(text) => Box::pin(RvWrite {
            deadline: None,
            shared: rv_shared(stream),
            data: text.into_bytes(),
            written: 0,
        }),
        Err(error) => Box::pin(async move { Err(error) }),
    }
}

/// `net::write_str_async`: the whole text, without blocking the other tasks.
pub fn rv_net_write_str_async(stream: &mut TcpStream, text: &str) -> Future<Result<(), Error>> {
    rv_rec_async("net::write_str_async", &[text], || rv_net_write_str_async_real(stream, text), rv_rec::enc_unit, rv_rec::dec_unit)
}

fn rv_net_write_str_async_real(stream: &mut TcpStream, text: &str) -> Future<Result<(), Error>> {
    Box::pin(RvWrite {
        deadline: None,
        shared: rv_shared(stream),
        data: text.as_bytes().to_vec(),
        written: 0,
    })
}

"##),
    r##"/// A future that is pending once: the other ready tasks run before it resumes.
pub fn rv_task_yield_now() -> Future<()> {
    Box::pin(RvYield(false))
}

pub fn rv_thread_spawn<A: Send + 'static, R: Send + 'static>(
    worker: fn(A) -> R,
    arg: A,
) -> JoinHandle<R> {
    match rv_det::sched() {
        None => JoinHandle {
            inner: Some(rv_spawn_deep(move || worker(arg))),
            det_id: None,
        },
        Some(s) => {
            let id = s.spawn_id();
            let inner = rv_spawn_deep(move || {
                s.enter(id);
                // A panicking thread must leave the scheduler too, or its
                // joiner waits forever (`test` goes on after a panic).
                let outcome =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker(arg)));
                s.exit();
                outcome.unwrap_or_else(|payload| std::panic::resume_unwind(payload))
            });
            s.switch();
            JoinHandle {
                inner: Some(inner),
                det_id: Some(id),
            }
        }
    }
}

/// A panic in any thread ends the process through the run-mode hook
/// (`panic: <message>`, exit code 1), so `join` only sees finished threads.
pub fn rv_thread_join<T>(mut handle: JoinHandle<T>) -> T {
    match handle.inner.take() {
        Some(inner) => {
            let thread = inner.thread().id();
            rv_det::wait_finished(handle.det_id);
            match inner.join() {
                Ok(value) => value,
                Err(payload) => {
                    // From here on it is the panic of the joining thread.
                    if let Some(report) = rv_take_report(thread) {
                        rv_keep_report(report);
                    }
                    std::panic::resume_unwind(payload)
                }
            }
        }
        None => panic!("thread handle already joined"),
    }
}

pub struct Channel<T> {
    sender: std::sync::mpsc::Sender<T>,
    receiver: std::sync::mpsc::Receiver<T>,
}

pub struct Sender<T> {
    inner: std::sync::mpsc::Sender<T>,
}

impl<T> Drop for Sender<T> {
    /// A receiver waiting under the deterministic scheduler may now see the
    /// end of the channel.
    fn drop(&mut self) {
        rv_det::event();
    }
}

pub struct Receiver<T> {
    inner: std::sync::mpsc::Receiver<T>,
}

pub fn rv_sync_channel<T>() -> Channel<T> {
    let (sender, receiver) = std::sync::mpsc::channel();
    Channel { sender, receiver }
}

pub fn rv_sync_sender<T>(channel: &Channel<T>) -> Sender<T> {
    Sender {
        inner: channel.sender.clone(),
    }
}

pub fn rv_sync_clone_sender<T>(sender: &Sender<T>) -> Sender<T> {
    Sender {
        inner: sender.inner.clone(),
    }
}

/// Consumes the channel: its own sender is dropped, so `recv` returns `None`
/// once every `Sender` taken from it is gone (CONC-4.2).
pub fn rv_sync_receiver<T>(channel: Channel<T>) -> Receiver<T> {
    Receiver {
        inner: channel.receiver,
    }
}

pub fn rv_sync_send<T>(sender: &Sender<T>, value: T) -> bool {
    let sent = sender.inner.send(value).is_ok();
    rv_det::event();
    rv_det::switch();
    sent
}

pub fn rv_sync_recv<T>(receiver: &Receiver<T>) -> Option<T> {
    if rv_det::sched().is_none() {
        return receiver.inner.recv().ok();
    }
    rv_det::switch();
    loop {
        match receiver.inner.try_recv() {
            Ok(value) => return Some(value),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
            Err(std::sync::mpsc::TryRecvError::Empty) => rv_det::block(),
        }
    }
}

/// An opaque C pointer (`std::ffi`, RFC-E11-SQLITE NAT-3.3). Ravum code can
/// only receive it from an `extern` function, pass it to another, or compare
/// it with null; it is stored as an address so this runtime holds no raw
/// pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CHandle(pub usize);

pub fn rv_ffi_null() -> CHandle {
    CHandle(0)
}

pub fn rv_ffi_is_null(handle: CHandle) -> bool {
    handle.0 == 0
}

pub fn rv_exit(code: i32) -> ! {
    std::process::exit(code)
}

#[track_caller]
pub fn rv_panic(message: &str) -> ! {
    panic!("{}", message)
}

// STD-8.1/STD-8.3: the panic text carries Ravum coordinates
// `file:line:column`. The column is passed by the emitter (the call's start);
// these helpers no longer derive coordinates from Rust's own locations.
pub fn rv_assert(condition: bool, file: &str, line: u32, column: u32) {
    if !condition {
        panic!("assertion failed: {}:{}:{}", file, line, column);
    }
}

pub fn rv_assert_msg(condition: bool, message: &str, file: &str, line: u32, column: u32) {
    if !condition {
        panic!(
            "assertion failed: {}:{}:{}: {}",
            file, line, column, message
        );
    }
}

/// D6 (2026-12-08): `math::sum_i64`, exact (`i128` cannot overflow for
/// fewer than 2^64 values). Large inputs are summed in parallel by scoped
/// threads; the result does not depend on the split (integer addition).
pub fn rv_math_sum_i64(values: &Vec<i64>) -> i128 {
    const CHUNK: usize = 1 << 16;
    let whole = |c: &[i64]| c.iter().map(|&x| x as i128).sum::<i128>();
    if values.len() < 2 * CHUNK {
        return whole(values);
    }
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(values.len() / CHUNK)
        .max(1);
    let size = values.len().div_ceil(workers);
    std::thread::scope(|s| {
        let parts: Vec<_> = values.chunks(size).map(|c| s.spawn(move || whole(c))).collect();
        parts
            .into_iter()
            .map(|p| p.join().expect("sum worker"))
            .sum()
    })
}

pub fn rv_assert_eq<T: std::fmt::Display + PartialEq + ?Sized>(
    left: &T,
    right: &T,
    file: &str,
    line: u32,
    column: u32,
) {
    if left != right {
        panic!(
            "assertion failed: {}:{}:{}: left = {}, right = {}",
            file, line, column, left, right
        );
    }
}

/// `assert_eq` for Ravum text comparisons between two different Rust types
/// (`String` versus `&str`): Rust's `PartialEq` cross-implementations apply.
pub fn rv_assert_eq_cross<A, B>(left: &A, right: &B, file: &str, line: u32, column: u32)
where
    A: std::fmt::Display + PartialEq<B> + ?Sized,
    B: std::fmt::Display + ?Sized,
{
    if left != right {
        panic!(
            "assertion failed: {}:{}:{}: left = {}, right = {}",
            file, line, column, left, right
        );
    }
}

"##,
    include_str!("../../ravum-lang-sema/src/ui_runtime_impl.rs"),
    include_str!("ui_node.rs"),
    include_str!("ui_prelude.rs"),
        )
    };
}

/// Complete runtime prelude, including networking and the optional UI queue.
pub const PRELUDE: &str = runtime!(concat);
pub(crate) const WITHOUT_NETWORK: &str = runtime!(omit);

/// Shared bounded UI queue, embedded from the canonical sema implementation.
pub const UI_RUNTIME: &str = ravum_lang_sema::ui_runtime::RUST_SOURCE;

/// Publication wrappers and the opaque Ravum-facing node handle.
pub const UI_PRELUDE: &str = concat!(include_str!("ui_node.rs"), include_str!("ui_prelude.rs"));
pub(crate) const UI_NODE: &str = include_str!("ui_node.rs");

/// STD-10.10/10.11, appended only for a program that calls `Vec::insert` or
/// `Vec::remove`.
pub(crate) const VEC_PRELUDE: &str = include_str!("vec_prelude.rs");

/// STD-3.8..3.20, appended only for a program that calls one of these
/// operations, so that the others carry none of it.
pub(crate) const DURABLE_PRELUDE: &str = concat!(
    include_str!("durable_fs.rs"),
    include_str!("durable_prelude.rs")
);

/// STD-23, appended only for a program that calls `std::time`.
pub(crate) const TIME_PRELUDE: &str = concat!(
    include_str!("time_clock.rs"),
    include_str!("time_prelude.rs")
);

/// Keep the complete runtime if its layout changes.
pub(crate) fn without_ui_queue(runtime: &str) -> Option<&str> {
    runtime
        .strip_suffix(UI_PRELUDE)
        .and_then(|prefix| prefix.strip_suffix(UI_RUNTIME))
}

/// Reload runtime (RFC-E11-HOT-RELOAD), appended after [`PRELUDE`] only when a
/// program is built with `GenOptions::reload`. Safe Rust only, like the
/// prelude. It defines the canonical state text (HR-1.1, §3) and the line
/// protocol that `ravum-lang watch --reload` speaks with the module.
pub const RELOAD_PRELUDE: &str = r##"// ---------------------------------------------------------------------------
// Ravum reload runtime (generated; do not edit by hand). Safe Rust only.
// ---------------------------------------------------------------------------

/// Canonical text of a state value: one line, fields in schema order.
pub trait RvCanon: Sized {
    fn rv_put(&self, out: &mut String);
    fn rv_get(input: &mut RvReader) -> Result<Self, String>;
}

pub struct RvReader {
    chars: Vec<char>,
    pos: usize,
}

impl RvReader {
    pub fn new(text: &str) -> RvReader {
        RvReader { chars: text.chars().collect(), pos: 0 }
    }
    pub fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }
    pub fn next_char(&mut self) -> Result<char, String> {
        let c = self.peek().ok_or_else(|| "unexpected end of state text".to_string())?;
        self.pos += 1;
        Ok(c)
    }
    pub fn expect(&mut self, wanted: char) -> Result<(), String> {
        let c = self.next_char()?;
        if c == wanted {
            Ok(())
        } else {
            Err(format!("expected `{}` at {}, found `{}`", wanted, self.pos - 1, c))
        }
    }
    pub fn token(&mut self) -> String {
        let mut text = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '-' {
                text.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        text
    }
    pub fn at_end(&self) -> bool {
        self.pos == self.chars.len()
    }
}

macro_rules! rv_canon_int {
    ($($t:ty),*) => {$(
        impl RvCanon for $t {
            fn rv_put(&self, out: &mut String) {
                out.push_str(&self.to_string());
            }
            fn rv_get(input: &mut RvReader) -> Result<Self, String> {
                let token = input.token();
                token.parse::<$t>().map_err(|_| format!("invalid integer `{}`", token))
            }
        }
    )*};
}
rv_canon_int!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);

impl RvCanon for f32 {
    fn rv_put(&self, out: &mut String) {
        out.push_str(&format!("x{:08x}", self.to_bits()));
    }
    fn rv_get(input: &mut RvReader) -> Result<Self, String> {
        input.expect('x')?;
        let token = input.token();
        u32::from_str_radix(&token, 16).map(f32::from_bits).map_err(|_| format!("invalid f32 `{}`", token))
    }
}

impl RvCanon for f64 {
    fn rv_put(&self, out: &mut String) {
        out.push_str(&format!("x{:016x}", self.to_bits()));
    }
    fn rv_get(input: &mut RvReader) -> Result<Self, String> {
        input.expect('x')?;
        let token = input.token();
        u64::from_str_radix(&token, 16).map(f64::from_bits).map_err(|_| format!("invalid f64 `{}`", token))
    }
}

impl RvCanon for bool {
    fn rv_put(&self, out: &mut String) {
        out.push(if *self { 't' } else { 'f' });
    }
    fn rv_get(input: &mut RvReader) -> Result<Self, String> {
        match input.next_char()? {
            't' => Ok(true),
            'f' => Ok(false),
            other => Err(format!("invalid bool `{}`", other)),
        }
    }
}

impl RvCanon for () {
    fn rv_put(&self, out: &mut String) {
        out.push('u');
    }
    fn rv_get(input: &mut RvReader) -> Result<Self, String> {
        input.expect('u')
    }
}

fn rv_put_text(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out.push('"');
}

fn rv_get_text(input: &mut RvReader) -> Result<String, String> {
    input.expect('"')?;
    let mut text = String::new();
    loop {
        match input.next_char()? {
            '"' => return Ok(text),
            '\\' => match input.next_char()? {
                '\\' => text.push('\\'),
                '"' => text.push('"'),
                'n' => text.push('\n'),
                'r' => text.push('\r'),
                other => return Err(format!("invalid escape `\\{}`", other)),
            },
            c => text.push(c),
        }
    }
}

impl RvCanon for String {
    fn rv_put(&self, out: &mut String) {
        rv_put_text(self, out);
    }
    fn rv_get(input: &mut RvReader) -> Result<Self, String> {
        rv_get_text(input)
    }
}

impl RvCanon for char {
    fn rv_put(&self, out: &mut String) {
        rv_put_text(&self.to_string(), out);
    }
    fn rv_get(input: &mut RvReader) -> Result<Self, String> {
        let text = rv_get_text(input)?;
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => Ok(c),
            _ => Err("invalid char".to_string()),
        }
    }
}

fn rv_get_items<T: RvCanon>(input: &mut RvReader) -> Result<Vec<T>, String> {
    input.expect('[')?;
    let mut items = Vec::new();
    while input.peek() != Some(']') {
        items.push(T::rv_get(input)?);
        input.expect(';')?;
    }
    input.expect(']')?;
    Ok(items)
}

impl<T: RvCanon> RvCanon for Vec<T> {
    fn rv_put(&self, out: &mut String) {
        out.push('[');
        for item in self {
            item.rv_put(out);
            out.push(';');
        }
        out.push(']');
    }
    fn rv_get(input: &mut RvReader) -> Result<Self, String> {
        rv_get_items(input)
    }
}

impl<T: RvCanon, const N: usize> RvCanon for [T; N] {
    fn rv_put(&self, out: &mut String) {
        out.push('[');
        for item in self.iter() {
            item.rv_put(out);
            out.push(';');
        }
        out.push(']');
    }
    fn rv_get(input: &mut RvReader) -> Result<Self, String> {
        let items: Vec<T> = rv_get_items(input)?;
        let found = items.len();
        items.try_into().map_err(|_| format!("expected {} array items, found {}", N, found))
    }
}

impl<T: RvCanon> RvCanon for Option<T> {
    fn rv_put(&self, out: &mut String) {
        match self {
            None => out.push('N'),
            Some(value) => {
                out.push('S');
                value.rv_put(out);
            }
        }
    }
    fn rv_get(input: &mut RvReader) -> Result<Self, String> {
        match input.next_char()? {
            'N' => Ok(None),
            'S' => Ok(Some(T::rv_get(input)?)),
            other => Err(format!("invalid option tag `{}`", other)),
        }
    }
}

impl<T: RvCanon, E: RvCanon> RvCanon for Result<T, E> {
    fn rv_put(&self, out: &mut String) {
        match self {
            Ok(value) => {
                out.push('O');
                value.rv_put(out);
            }
            Err(value) => {
                out.push('E');
                value.rv_put(out);
            }
        }
    }
    fn rv_get(input: &mut RvReader) -> Result<Self, String> {
        match input.next_char()? {
            'O' => Ok(Ok(T::rv_get(input)?)),
            'E' => Ok(Err(E::rv_get(input)?)),
            other => Err(format!("invalid result tag `{}`", other)),
        }
    }
}

macro_rules! rv_canon_tuple {
    ($($name:ident),+) => {
        impl<$($name: RvCanon),+> RvCanon for ($($name,)+) {
            fn rv_put(&self, out: &mut String) {
                let ($($name,)+) = self;
                out.push('(');
                $( $name.rv_put(out); out.push(';'); )+
                out.push(')');
            }
            fn rv_get(input: &mut RvReader) -> Result<Self, String> {
                input.expect('(')?;
                let value = ($( { let item = $name::rv_get(input)?; input.expect(';')?; item }, )+);
                input.expect(')')?;
                Ok(value)
            }
        }
    };
}
rv_canon_tuple!(A);
rv_canon_tuple!(A, B);
rv_canon_tuple!(A, B, C);
rv_canon_tuple!(A, B, C, D);
rv_canon_tuple!(A, B, C, D, E);
rv_canon_tuple!(A, B, C, D, E, F);

/// Enum tag: variant index, then `(`.
pub fn rv_get_tag(input: &mut RvReader) -> Result<usize, String> {
    let token = input.token();
    let tag = token.parse::<usize>().map_err(|_| format!("invalid variant tag `{}`", token))?;
    input.expect('(')?;
    Ok(tag)
}

pub fn rv_canon_text<T: RvCanon>(value: &T) -> String {
    let mut out = String::new();
    value.rv_put(&mut out);
    out
}

pub fn rv_canon_parse<T: RvCanon>(text: &str) -> Result<T, String> {
    let mut input = RvReader::new(text);
    let value = T::rv_get(&mut input)?;
    if input.at_end() {
        Ok(value)
    } else {
        Err("trailing text after the state".to_string())
    }
}

/// Marker of a protocol reply on stdout; any other line is program output.
const RV_REPLY: &str = "\u{1}rvr ";

fn rv_reply(nonce: &str, text: &str) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}{} {}", RV_REPLY, nonce, text);
    let _ = out.flush();
}

fn rv_ok<T: RvCanon>(state: &T) -> String {
    format!("ok {}", rv_canon_text(state))
}

/// A host killed with no cleanup must not leave a module spinning.
#[cfg(unix)]
fn rv_exit_with_parent() {
    let parent = std::os::unix::process::parent_id();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if std::os::unix::process::parent_id() != parent {
            std::process::exit(1);
        }
    });
}

#[cfg(not(unix))]
fn rv_exit_with_parent() {}

fn rv_one_line(text: &str) -> String {
    text.replace(RV_PANIC_ARROW, " --> ").replace('\n', " ").replace('\r', " ")
}

/// Run `body` and report a panic as `Err(message)` (the test hook captures it).
fn rv_guard<R>(body: impl FnOnce() -> R) -> Result<R, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(value) => Ok(value),
        Err(payload) => Err(rv_take_panic_report(&*payload)),
    }
}

/// Module side of the reload protocol. One command per stdin line, led by the
/// host's nonce; one reply per command, bearing that nonce. The state lives here between two `step` commands (HR-1.2); a
/// panic in `step` or `migrate` leaves the previous state in place (HR-1.5).
/// A success replies `ok <state>`: the host keeps that copy (HR-1.10).
pub fn rv_reload_main<S: RvCanon + Clone, O: RvCanon>(
    schema: &str,
    old_schema: Option<&str>,
    init: fn() -> S,
    step: fn(S, String) -> S,
    migrate: Option<fn(O) -> S>,
) -> std::process::ExitCode {
    crate::rv_install_test_panic_hook(crate::__RV_LINES);
    rv_exit_with_parent();
    let stdin = std::io::stdin();
    let mut state: Option<S> = None;
    let mut line = String::new();
    loop {
        line.clear();
        match std::io::BufRead::read_line(&mut stdin.lock(), &mut line) {
            Ok(0) | Err(_) => return std::process::ExitCode::SUCCESS,
            Ok(_) => {}
        }
        let command = line.strip_suffix('\n').unwrap_or(&line);
        let command = command.strip_suffix('\r').unwrap_or(command);
        let (nonce, command) = command.split_once(' ').unwrap_or((command, ""));
        let reply = |text: &str| rv_reply(nonce, text);
        let (verb, rest) = match command.find(' ') {
            Some(at) => (&command[..at], &command[at + 1..]),
            None => (command, ""),
        };
        match verb {
            "schema" => reply(&format!("schema {} {}", schema, old_schema.unwrap_or("-"))),
            "init" => match rv_guard(|| {
                crate::rv_ui_reset();
                let value = init();
                crate::rv_ui_finish();
                value
            }) {
                Ok(value) => {
                    reply(&rv_ok(&value));
                    state = Some(value);
                }
                Err(text) => reply(&format!("panic {}", rv_one_line(&text))),
            },
            "load" => match rv_canon_parse::<S>(rest) {
                Ok(value) => {
                    reply(&rv_ok(&value));
                    state = Some(value);
                }
                Err(text) => reply(&format!("err {}", rv_one_line(&text))),
            },
            "migrate" => match (migrate, rv_canon_parse::<O>(rest)) {
                (None, _) => reply("err this module has no `migrate`"),
                (Some(_), Err(text)) => reply(&format!("err {}", rv_one_line(&text))),
                (Some(convert), Ok(old)) => match rv_guard(move || {
                    crate::rv_ui_reset();
                    let value = convert(old);
                    crate::rv_ui_finish();
                    value
                }) {
                    Ok(value) => {
                        reply(&rv_ok(&value));
                        state = Some(value);
                    }
                    Err(text) => reply(&format!("panic {}", rv_one_line(&text))),
                },
            },
            "step" => match &state {
                None => reply("err no state"),
                Some(current) => {
                    let before = current.clone();
                    let event = rest.to_string();
                    match rv_guard(move || {
                        crate::rv_ui_reset();
                        let value = step(before, event);
                        crate::rv_ui_finish();
                        value
                    }) {
                        Ok(value) => {
                            reply(&rv_ok(&value));
                            state = Some(value);
                        }
                        Err(text) => reply(&format!("panic {}", rv_one_line(&text))),
                    }
                }
            },
            other => reply(&format!("err unknown command `{}`", rv_one_line(other))),
        }
    }
}
"##;

#[cfg(test)]
mod tests {
    use super::PRELUDE;

    #[test]
    fn prelude_is_embedded_and_safe() {
        assert!(PRELUDE.contains("pub struct Error"));
        assert!(PRELUDE.contains("pub fn rv_assert("));
        assert!(PRELUDE.contains("pub fn rv_assert_eq<"));
        assert!(PRELUDE.contains("pub fn rv_test("));
        assert!(PRELUDE.contains("pub fn rv_test_result("));
        assert!(PRELUDE.contains(super::UI_RUNTIME));
        assert!(PRELUDE.ends_with(super::UI_PRELUDE));
        // The reload runtime is safe Rust too, and holds the protocol entry.
        assert!(!super::RELOAD_PRELUDE.contains("unsafe"));
        assert!(!super::RELOAD_PRELUDE.contains("*mut "));
        assert!(super::RELOAD_PRELUDE.contains("pub fn rv_reload_main<"));
        for source in [PRELUDE, super::UI_RUNTIME, super::UI_PRELUDE] {
            for forbidden in ["unsafe fn", "unsafe {", "transmute(", "*const ", "*mut "] {
                assert!(
                    !source.contains(forbidden),
                    "prelude must not use `{forbidden}`"
                );
            }
        }
        assert!(PRELUDE.ends_with('\n'));
        assert!(super::UI_RUNTIME.ends_with('\n'));
        assert!(super::UI_PRELUDE.ends_with('\n'));
    }

    #[test]
    fn prelude_does_not_weaken_overflow_checks() {
        for forbidden in [
            "wrapping_add",
            "wrapping_sub",
            "wrapping_mul",
            "overflow-checks=off",
            "overflow_checks=off",
        ] {
            assert!(
                !PRELUDE.contains(forbidden),
                "prelude must not weaken overflow checks: {forbidden}"
            );
        }
    }
}
