//! Builtin free functions, constants and method lowering tables.
//!
//! Extracted from `emit` by E4 (P-6), no behaviour change.

/// A free function of the Ravum standard library and how it is emitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FreeBuiltin {
    Println,
    Print,
    Eprintln,
    ReadLine,
    Args,
    EnvVar,
    FsReadToString,
    FsWriteString,
    FsExists,
    /// STD-3.8..3.20: `(rust function, arity)`.
    FsDurable(&'static str, usize),
    /// STD-23: `(rust function, arity)`.
    Time(&'static str, usize),
    /// `std::net::<name>`, emitted as `crate::rv_net_<name>(args)`
    /// (RFC-E11-NET-HTTP §3).
    Net(&'static str),
    /// `std::thread::<name>` / `std::sync::<name>`, emitted as
    /// `crate::rv_<module>_<name>(args)` (RFC-E11-CONCURRENCY §3).
    Conc(&'static str),
    /// `std::ui::<name>`, emitted as `crate::rv_ui_<name>(args)`.
    Ui(&'static str),
    Exit,
    Panic,
    Assert,
    AssertEq,
    Drop,
    StringFrom,
    ErrorNew,
    /// Emit `path(args)` verbatim: associated constructors of prelude types
    /// (`Vec::new`, `Vec::with_capacity`, `String::new`).
    RustPath(&'static str),
    ParseI64,
    ParseF64,
    MathUnary(&'static str),
    MathBinary(&'static str),
    /// `Option::Some` / `Result::Ok` ... (variant constructors that arrive as
    /// builtin free functions because `Option`/`Result` are prelude types).
    VariantCtor,
}

pub(super) fn builtin_free(path: &str) -> Option<FreeBuiltin> {
    let path = path.strip_prefix("std::").unwrap_or(path);
    Some(match path {
        "io::println" | "println" => FreeBuiltin::Println,
        "io::print" | "print" => FreeBuiltin::Print,
        "io::eprintln" | "eprintln" => FreeBuiltin::Eprintln,
        "io::read_line" | "read_line" => FreeBuiltin::ReadLine,
        "env::args" | "args" => FreeBuiltin::Args,
        "env::var" | "env_var" => FreeBuiltin::EnvVar,
        "fs::read_to_string" | "read_to_string" => FreeBuiltin::FsReadToString,
        "fs::write_string" | "write_string" => FreeBuiltin::FsWriteString,
        "fs::exists" | "exists" => FreeBuiltin::FsExists,
        "fs::write_atomic" => FreeBuiltin::FsDurable("rv_fs_write_atomic", 2),
        "fs::append_string" => FreeBuiltin::FsDurable("rv_fs_append_string", 2),
        "fs::rename" => FreeBuiltin::FsDurable("rv_fs_rename", 2),
        "fs::remove_file" => FreeBuiltin::FsDurable("rv_fs_remove_file", 1),
        "fs::create_dir" => FreeBuiltin::FsDurable("rv_fs_create_dir", 1),
        "time::now_ms" => FreeBuiltin::Time("rv_time_now_ms", 0),
        "time::monotonic_ms" => FreeBuiltin::Time("rv_time_monotonic_ms", 0),
        "time::sleep_ms" => FreeBuiltin::Time("rv_time_sleep_ms", 1),
        "net::listen" => FreeBuiltin::Net("listen"),
        "net::local_port" => FreeBuiltin::Net("local_port"),
        "net::accept" => FreeBuiltin::Net("accept"),
        "net::connect" => FreeBuiltin::Net("connect"),
        "net::connect_timeout" => FreeBuiltin::Net("connect_timeout"),
        "net::set_timeout" => FreeBuiltin::Net("set_timeout"),
        "net::connect_timeout_async" => FreeBuiltin::Net("connect_timeout_async"),
        "net::read_line" => FreeBuiltin::Net("read_line"),
        "net::read_exact" => FreeBuiltin::Net("read_exact"),
        "net::write_str" => FreeBuiltin::Net("write_str"),
        "net::accept_async" => FreeBuiltin::Net("accept_async"),
        "net::connect_async" => FreeBuiltin::Net("connect_async"),
        "net::read_line_async" => FreeBuiltin::Net("read_line_async"),
        "net::read_exact_async" => FreeBuiltin::Net("read_exact_async"),
        "net::write_str_async" => FreeBuiltin::Net("write_str_async"),
        "thread::spawn" => FreeBuiltin::Conc("thread_spawn"),
        "task::block_on" => FreeBuiltin::Conc("task_block_on"),
        "task::timeout" => FreeBuiltin::Conc("task_timeout"),
        "task::spawn" => FreeBuiltin::Conc("task_spawn"),
        "task::yield_now" => FreeBuiltin::Conc("task_yield_now"),
        "http::read_request" => FreeBuiltin::Conc("http_read_request"),
        "http::read_request_async" => FreeBuiltin::Conc("http_read_request_async"),
        "http::method" => FreeBuiltin::Conc("http_method"),
        "http::path" => FreeBuiltin::Conc("http_path"),
        "http::header" => FreeBuiltin::Conc("http_header"),
        "http::body" => FreeBuiltin::Conc("http_body"),
        "http::respond" => FreeBuiltin::Conc("http_respond"),
        "http::respond_async" => FreeBuiltin::Conc("http_respond_async"),
        "http::get" => FreeBuiltin::Conc("http_get"),
        "http::post" => FreeBuiltin::Conc("http_post"),
        "http::get_async" => FreeBuiltin::Conc("http_get_async"),
        "http::post_async" => FreeBuiltin::Conc("http_post_async"),
        "http::status" => FreeBuiltin::Conc("http_status"),
        "http::response_body" => FreeBuiltin::Conc("http_response_body"),
        "ffi::null" => FreeBuiltin::Conc("ffi_null"),
        "ffi::is_null" => FreeBuiltin::Conc("ffi_is_null"),
        "thread::join" => FreeBuiltin::Conc("thread_join"),
        "sync::channel" => FreeBuiltin::Conc("sync_channel"),
        "sync::sender" => FreeBuiltin::Conc("sync_sender"),
        "sync::clone_sender" => FreeBuiltin::Conc("sync_clone_sender"),
        "sync::receiver" => FreeBuiltin::Conc("sync_receiver"),
        "sync::send" => FreeBuiltin::Conc("sync_send"),
        "sync::recv" => FreeBuiltin::Conc("sync_recv"),
        "ui::node" => FreeBuiltin::Ui("node"),
        "ui::retire" => FreeBuiltin::Ui("retire"),
        "ui::emit_begin" => FreeBuiltin::Ui("emit_begin"),
        "ui::emit_dir" => FreeBuiltin::Ui("emit_dir"),
        "ui::emit_len" => FreeBuiltin::Ui("emit_len"),
        "ui::emit_style" => FreeBuiltin::Ui("emit_style"),
        "ui::emit_style_u32" => FreeBuiltin::Ui("emit_style_u32"),
        "ui::emit_style3" => FreeBuiltin::Ui("emit_style3"),
        "ui::emit_cursor" => FreeBuiltin::Ui("emit_cursor"),
        "ui::emit_text" => FreeBuiltin::Ui("emit_text"),
        "ui::emit_end" => FreeBuiltin::Ui("emit_end"),
        "ui::snapshot" => FreeBuiltin::Ui("snapshot"),
        "process::exit" | "exit" => FreeBuiltin::Exit,
        "panic::panic" | "panic" => FreeBuiltin::Panic,
        "panic::assert" | "assert" => FreeBuiltin::Assert,
        "panic::assert_eq" | "assert_eq" => FreeBuiltin::AssertEq,
        "mem::drop" | "drop" => FreeBuiltin::Drop,
        "string::from" | "String::from" | "str::from" => FreeBuiltin::StringFrom,
        "Error::new" | "error::new" => FreeBuiltin::ErrorNew,
        "Vec::new" | "vec::new" => FreeBuiltin::RustPath("Vec::new"),
        "Map::new" => FreeBuiltin::RustPath("crate::Map::new"),
        "Arena::new" => FreeBuiltin::RustPath("crate::Arena::new"),
        "string::join" | "std::string::join" => FreeBuiltin::RustPath("crate::rv_text_join"),
        "math::sum_i64" | "std::math::sum_i64" => FreeBuiltin::RustPath("crate::rv_math_sum_i64"),
        "Vec::with_capacity" | "vec::with_capacity" => FreeBuiltin::RustPath("Vec::with_capacity"),
        "String::new" | "string::new" => FreeBuiltin::RustPath("String::new"),
        "string::parse_i64" | "parse_i64" | "str::parse_i64" => FreeBuiltin::ParseI64,
        "string::parse_f64" | "parse_f64" | "str::parse_f64" => FreeBuiltin::ParseF64,
        "math::abs" | "abs" => FreeBuiltin::MathUnary("abs"),
        "math::sqrt" | "sqrt" => FreeBuiltin::MathUnary("sqrt"),
        "math::floor" | "floor" => FreeBuiltin::MathUnary("floor"),
        "math::ceil" | "ceil" => FreeBuiltin::MathUnary("ceil"),
        "math::round" | "round" => FreeBuiltin::MathUnary("round"),
        "math::sin" | "sin" => FreeBuiltin::MathUnary("sin"),
        "math::cos" | "cos" => FreeBuiltin::MathUnary("cos"),
        "math::tan" | "tan" => FreeBuiltin::MathUnary("tan"),
        "math::exp" | "exp" => FreeBuiltin::MathUnary("exp"),
        "math::ln" | "ln" => FreeBuiltin::MathUnary("ln"),
        "math::log10" | "log10" => FreeBuiltin::MathUnary("log10"),
        "math::pow" | "pow" => FreeBuiltin::MathBinary("powf"),
        "math::min" | "min" => FreeBuiltin::MathBinary("min"),
        "math::max" | "max" => FreeBuiltin::MathBinary("max"),
        _ => {
            if is_option_or_result_ctor(path) {
                FreeBuiltin::VariantCtor
            } else {
                return None;
            }
        }
    })
}

/// `Option::Some`, `Result::Ok`, `Some`, `Ok` ... (unqualified accepted).
pub(super) fn is_option_or_result_ctor(path: &str) -> bool {
    let segments: Vec<&str> = path.split("::").collect();
    // `split` yields at least one (possibly empty) segment.
    let last = &segments[segments.len() - 1];
    let accepted = ["Some", "None", "Ok", "Err"];
    if !accepted.contains(last) {
        return false;
    }
    segments.len() == 1
        || matches!(
            segments.get(segments.len() - 2).copied(),
            Some("Option") | Some("Result")
        )
}

/// The Rust spelling of a builtin constant. The resolver produces exactly one,
/// `Option::None` (resolve/paths.rs); `math::PI` and the primitive associated
/// constants are `E-RES-UNKNOWN` in Core 1.0, so any other path is a defect
/// upstream and the caller refuses it.
pub(super) fn builtin_const(path: &str) -> Option<String> {
    match path.strip_prefix("std::").unwrap_or(path) {
        "Option::None" | "None" => Some("None".to_string()),
        _ => None,
    }
}

/// Builtin methods that need more than a direct `.name(args)` call.
pub(super) fn builtin_method_special(owner: &str, method: &str, receiver: &str) -> Option<String> {
    let rendered = match (owner, method) {
        (_, "to_string") => format!("format!(\"{{}}\", {receiver})"),
        // OWN-6.14: a structural clone is Rust's derived `Clone` (every user
        // type derives it; the checker refused the non-clonable ones).
        ("Clone", "clone" | "copy") => format!("{receiver}.clone()"),
        // STD-11.2 (MUST): the panic texts are fixed and the `Err` content
        // is not formatted; Rust's own `unwrap` prints neither.
        ("Option", "unwrap") => format!(
            "match {receiver} {{ Some(rv_v) => rv_v, None => panic!(\"called Option::unwrap on None\") }}"
        ),
        ("Result", "unwrap") => format!(
            "match {receiver} {{ Ok(rv_v) => rv_v, Err(_) => panic!(\"called Result::unwrap on an Err value\") }}"
        ),
        // `str::as_str` (STD-11.4) is the identity on a text reference: the
        // receiver is already a `&str`, and Rust's `str` has no such method.
        ("str", "as_str") => format!("({receiver})"),
        ("String", "trim") | ("str", "trim") => format!("{receiver}.trim().to_string()"),
        ("String", "lines") | ("str", "lines") => {
            format!("{receiver}.lines().map(|rv_line| rv_line.to_string()).collect::<Vec<String>>()")
        }
        ("String", "parse_i64") | ("str", "parse_i64") => format!(
            "crate::rv_parse_i64(({receiver}).as_ref()).map_err(crate::Error::new)"
        ),
        ("String", "parse_f64") | ("str", "parse_f64") => format!(
            "crate::rv_parse_f64(({receiver}).as_ref()).map_err(crate::Error::new)"
        ),
        _ => return None,
    };
    // These special forms take no argument in Core 1.0 (typeck checks the
    // arity), so the rendered arguments are never needed.
    Some(rendered)
}

/// Rust method name that exists on a builtin owner, exactly as listed by the
/// Ravum Core 1.0 stdlib. Anything else is reported as an explicit
/// [`CodegenError`]: the generator never guesses a Rust method name.
pub(super) fn builtin_method_is_direct(owner: &str, method: &str) -> bool {
    const STRING: &[&str] = &[
        "len",
        "is_empty",
        "as_str",
        "push_str",
        "push",
        "clone",
        "to_uppercase",
        "to_lowercase",
        "contains",
        "replace",
        "starts_with",
        "ends_with",
        "find",
        "is_char_boundary",
    ];
    const STR: &[&str] = &[
        "len",
        "is_empty",
        "to_uppercase",
        "to_lowercase",
        "contains",
        "replace",
        "starts_with",
        "ends_with",
        "find",
        "is_char_boundary",
    ];
    const VEC: &[&str] = &[
        "len", "is_empty", "push", "pop", "clear", "clone", "as_slice", "contains",
    ];
    const SLICE: &[&str] = &["len", "is_empty"];
    const MAP: &[&str] = &[
        "len",
        "is_empty",
        "insert",
        "remove",
        "contains_key",
        "get",
        "get_mut",
    ];
    const ARENA: &[&str] = &[
        "len", "is_empty", "insert", "contains", "get", "get_mut", "remove",
    ];
    const OPTION: &[&str] = &["is_some", "is_none", "unwrap", "unwrap_or", "ok_or"];
    const RESULT: &[&str] = &["is_ok", "is_err", "unwrap", "unwrap_or", "ok", "err"];
    const FLOAT: &[&str] = &[
        "abs", "sqrt", "floor", "ceil", "round", "powf", "min", "max", "sin", "cos", "tan", "exp",
        "ln", "log10",
    ];
    const SIGNED: &[&str] = &[
        "abs",
        // RFC-RT-TRAPS-1 explicit forms (Rust methods exist on every integer
        // type; `checked_*` returns `Option`, which the type checker enforced).
        "wrapping_add",
        "wrapping_sub",
        "wrapping_mul",
        "wrapping_neg",
        "saturating_add",
        "saturating_sub",
        "saturating_mul",
        "saturating_neg",
        "checked_add",
        "checked_sub",
        "checked_mul",
        "checked_div",
        "checked_rem",
        "checked_neg",
    ];
    match owner {
        "String" => STRING.contains(&method),
        "str" => STR.contains(&method),
        "Vec" => VEC.contains(&method),
        "Map" => MAP.contains(&method),
        "Arena" => ARENA.contains(&method),
        "slice" | "Slice" | "[T]" => SLICE.contains(&method),
        "Option" => OPTION.contains(&method),
        "Result" => RESULT.contains(&method),
        "f32" | "f64" => FLOAT.contains(&method),
        "int" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" => SIGNED.contains(&method),
        _ => false,
    }
}

/// Split a canonical builtin method path into `(owner, method)`.
pub(super) fn split_builtin_method(path: &str) -> Option<(&str, &str)> {
    let path = path.strip_prefix("std::").unwrap_or(path);
    let segments: Vec<&str> = path.split("::").filter(|s| !s.is_empty()).collect();
    if segments.len() < 2 {
        return None;
    }
    let method = segments[segments.len() - 1];
    let owner = segments[segments.len() - 2];
    Some((owner, method))
}

/// Normalize `&String`, `&mut Vec<T>`, `Vec<T>` ... to the bare builtin owner.
pub(super) fn normalize_owner(owner: &str) -> String {
    let mut text = owner.trim();
    if let Some(rest) = text.strip_prefix('&') {
        text = rest.trim();
    }
    if let Some(rest) = text.strip_prefix("mut ") {
        text = rest.trim();
    }
    if let Some(position) = text.find('<') {
        text = &text[..position];
    }
    text.trim().to_string()
}
