//! UI-D30, decision D1a (2026-12-06): the typed host table is the **only**
//! way IR code reaches the system. This guard classifies every builtin of
//! the checker whose effects touch the system (`io`, `fs`, `net`, `thread`,
//! `async`): each one is either an operation of the standard host table with
//! the same signature, a dedicated IR construct, or refused by design with a
//! named reason. A new system builtin fails this test until someone decides
//! where it goes — it can never slip past the table silently.

use ravum_lang_ir::interp::{Host, HostVal, StdHost};
use ravum_lang_ir::ir::{
    drop_op_name, std_host_table, std_host_table_v1, std_host_table_v2, std_host_table_v3, HostTy,
    Opaque,
};
use ravum_lang_sema::builtins::BUILTIN_FNS;
use ravum_lang_sema::facts::Effect;

/// Dedicated IR constructs (not host operations).
const IR_CONSTRUCTS: &[(&str, &str)] = &[
    ("std::io::print", "Inst::Print"),
    ("std::io::println", "Inst::Print"),
    ("std::io::eprintln", "Inst::Print"),
    ("std::process::exit", "Term::Exit (IR 1.22)"),
    ("std::thread::spawn", "Inst::Spawn (IR 1.25)"),
    ("std::thread::join", "Inst::Join (IR 1.25)"),
];

/// Module prefixes the IR refuses by design, with the decision behind it.
const REFUSED: &[(&str, &str)] = &[(
    "std::task::",
    "async runtime (opaque `Future`), outside Core IR",
)];

/// IR v1.23 (DEC-1220-1): builtins lowered through **typed opaque handles**
/// of the standard table, with the table operations each one uses. The
/// operations a builtin needs in two steps (`recv`, `read_line`) are
/// internal names, never source builtins.
const HANDLE_LOWERED: &[(&str, &[&str])] = &[
    ("std::sync::channel", &["std::sync::channel"]),
    ("std::sync::sender", &["std::sync::sender"]),
    ("std::sync::clone_sender", &["std::sync::clone_sender"]),
    ("std::sync::receiver", &["std::sync::receiver"]),
    ("std::sync::send", &["std::sync::send"]),
    (
        "std::sync::recv",
        &["std::sync::recv_ready", "std::sync::recv_take"],
    ),
    ("std::http::read_request", &["std::http::read_request"]),
    (
        "std::http::header",
        &["std::http::header_ready", "std::http::header_take"],
    ),
    ("std::http::respond", &["std::http::respond"]),
    ("std::http::get", &["std::http::get"]),
    ("std::http::post", &["std::http::post"]),
    ("std::http::status", &["std::http::status"]),
    ("std::http::response_body", &["std::http::response_body"]),
    ("std::http::method", &["std::http::method"]),
    ("std::http::path", &["std::http::path"]),
    ("std::http::body", &["std::http::body"]),
    ("std::net::connect_async", &["std::net::connect_async"]),
    ("std::net::accept_async", &["std::net::accept_async"]),
    (
        "std::net::read_line_async",
        &[
            "std::net::read_line_ready_async",
            "std::net::read_line_take",
        ],
    ),
    ("std::net::write_str_async", &["std::net::write_str_async"]),
    (
        "std::net::read_exact_async",
        &["std::net::read_exact_async"],
    ),
    (
        "std::http::read_request_async",
        &["std::http::read_request_async"],
    ),
    ("std::http::get_async", &["std::http::get_async"]),
    ("std::http::post_async", &["std::http::post_async"]),
    ("std::http::respond_async", &["std::http::respond_async"]),
    ("std::net::listen", &["std::net::listen"]),
    ("std::net::local_port", &["std::net::local_port"]),
    ("std::net::accept", &["std::net::accept"]),
    ("std::net::connect", &["std::net::connect"]),
    ("std::net::connect_timeout", &["std::net::connect_timeout"]),
    (
        "std::net::connect_timeout_async",
        &["std::net::connect_timeout_async"],
    ),
    ("std::net::set_timeout", &["std::net::set_timeout"]),
    (
        "std::net::read_line",
        &["std::net::read_line_ready", "std::net::read_line_take"],
    ),
    ("std::net::read_exact", &["std::net::read_exact"]),
    ("std::net::write_str", &["std::net::write_str"]),
];

/// Whether the table operation `name` belongs to the handle family (used by
/// a [`HANDLE_LOWERED`] builtin, or the drop of a handle kind).
fn is_handle_op(name: &str) -> bool {
    HANDLE_LOWERED.iter().any(|(_, ops)| ops.contains(&name))
        || Opaque::ALL.iter().any(|k| drop_op_name(*k) == name)
}

/// Host kind of a checker parameter/result type of a handle builtin
/// (channel elements are `i64` only: `T` is `i64`).
fn handle_kind(ty: &str) -> Option<HostTy> {
    let ty = ty
        .strip_prefix("Result<")
        .and_then(|t| t.strip_suffix(", Error>"))
        .unwrap_or(ty);
    let ty = ty
        .strip_prefix("&mut ")
        .or_else(|| ty.strip_prefix('&'))
        .unwrap_or(ty);
    Some(match ty {
        "Channel<T>" => HostTy::Handle(Opaque::ChannelI64),
        "Sender<T>" => HostTy::Handle(Opaque::SenderI64),
        "Receiver<T>" => HostTy::Handle(Opaque::ReceiverI64),
        "TcpListener" => HostTy::Handle(Opaque::TcpListener),
        "HttpRequest" => HostTy::Handle(Opaque::HttpRequest),
        "HttpResponse" => HostTy::Handle(Opaque::HttpResponse),
        "TcpStream" => HostTy::Handle(Opaque::TcpStream),
        "T" => HostTy::I64,
        "str" | "String" => HostTy::Str,
        "usize" | "u16" | "u64" => HostTy::U64,
        "bool" => HostTy::Bool,
        "()" => HostTy::Unit,
        _ => return None,
    })
}
fn touches_system(effects: &[Effect]) -> bool {
    effects.iter().any(|e| {
        matches!(
            e,
            Effect::Io | Effect::Fs | Effect::Net | Effect::Thread | Effect::Async | Effect::Nondet
        )
    })
}

fn param_kind(ty: &str) -> Option<HostTy> {
    match ty {
        "&str" => Some(HostTy::Str),
        "&Vec<i64>" => Some(HostTy::VecI64),
        "bool" => Some(HostTy::Bool),
        "i64" => Some(HostTy::I64),
        "u64" => Some(HostTy::U64),
        "f64" => Some(HostTy::F64),
        _ => None,
    }
}

/// Kind of the host result behind a Ravum return type (`Result<T, Error>`
/// is the failure-as-a-value shape; the value kind is `T`'s).
fn ret_kind(ty: &str) -> Option<HostTy> {
    let inner = ty
        .strip_prefix("Result<")
        .and_then(|t| t.strip_suffix(", Error>"))
        .unwrap_or(ty);
    match inner {
        "i128" => Some(HostTy::I128),
        "()" => Some(HostTy::Unit),
        "String" => Some(HostTy::Str),
        "Vec<String>" => Some(HostTy::StrVec),
        "bool" => Some(HostTy::Bool),
        "i64" => Some(HostTy::I64),
        "u64" => Some(HostTy::U64),
        "f64" => Some(HostTy::F64),
        _ => None,
    }
}

#[test]
fn every_system_builtin_is_a_host_op_an_ir_construct_or_refused_by_name() {
    let table = std_host_table();
    let mut unclassified = Vec::new();
    for sig in BUILTIN_FNS.iter().filter(|s| touches_system(s.effects)) {
        let handled = HANDLE_LOWERED.iter().any(|(p, _)| *p == sig.path);
        let in_table = !handled && table.ops.iter().any(|op| op.name == sig.path);
        let construct = IR_CONSTRUCTS.iter().any(|(p, _)| *p == sig.path);
        let refused = REFUSED.iter().any(|(p, _)| sig.path.starts_with(p));
        match (in_table, construct, refused, handled) {
            (true, false, false, false)
            | (false, true, false, false)
            | (false, false, true, false)
            | (false, false, false, true) => {}
            _ => unclassified.push(format!(
                "{} (table {in_table}, construct {construct}, refused {refused}, handle {handled})",
                sig.path
            )),
        }
    }
    assert!(
        unclassified.is_empty(),
        "system builtins without exactly one decision:\n{}",
        unclassified.join("\n")
    );
}

#[test]
fn every_host_op_matches_its_checker_signature() {
    for op in std_host_table().ops {
        if is_handle_op(&op.name) {
            continue; // checked by `every_handle_builtin_maps_onto_typed_handle_ops`
        }
        let sig = BUILTIN_FNS
            .iter()
            .find(|s| s.path == op.name)
            .unwrap_or_else(|| panic!("host op `{}` is not a checker builtin", op.name));
        let params: Vec<Option<HostTy>> = sig.params.iter().map(|p| param_kind(p)).collect();
        assert_eq!(
            params,
            op.params.iter().copied().map(Some).collect::<Vec<_>>(),
            "parameters of `{}`",
            op.name
        );
        assert_eq!(ret_kind(sig.ret), Some(op.ret), "result of `{}`", op.name);
        assert!(
            touches_system(sig.effects)
                || (op.name == "std::math::sum_i64" && sig.effects.is_empty()),
            "`{}` is in the host table but is neither a system builtin nor the pure D6 operation",
            op.name
        );
    }
}

#[test]
fn the_classification_lists_are_disjoint_and_name_existing_builtins() {
    let table = std_host_table();
    for (path, why) in IR_CONSTRUCTS {
        assert!(
            BUILTIN_FNS.iter().any(|s| s.path == *path),
            "{path} ({why}) is not a builtin"
        );
        assert!(!table.ops.iter().any(|op| op.name == *path), "{path}");
    }
    for (prefix, why) in REFUSED {
        assert!(
            BUILTIN_FNS.iter().any(|s| s.path.starts_with(prefix)),
            "{prefix} ({why}) names no builtin"
        );
        assert!(
            !table.ops.iter().any(|op| op.name.starts_with(prefix)),
            "{prefix} is both refused and in the table"
        );
    }
}

#[test]
fn d6_appends_one_operation_and_standard_hosts_dispatch_their_own_version() {
    let v1 = std_host_table_v1();
    let v2 = std_host_table_v2();
    assert_eq!(v1.version, "ravum-std-host-1");
    assert_eq!(v2.version, "ravum-std-host-2");
    let sum = v1.ops.len();
    assert_eq!(sum, 6);
    assert_eq!(v2.ops.len(), sum + 1);
    assert_eq!(v2.ops[..sum], v1.ops);
    assert_eq!(v2.ops[sum].name, "std::math::sum_i64");
    assert_eq!(v2.ops[sum].params, [HostTy::VecI64]);
    assert_eq!(v2.ops[sum].ret, HostTy::I128);
    let mut legacy = StdHost::legacy_v1(vec!["app".into()]);
    assert_eq!(legacy.table(), &v1);
    assert_eq!(
        legacy.call(0, vec![]),
        Ok(HostVal::StrVec(vec!["app".into()]))
    );
    assert!(legacy
        .call(sum as u32, vec![HostVal::VecI64(vec![])])
        .is_err());
    let mut host = StdHost::new(vec![]);
    assert!(host.call(sum as u32, vec![HostVal::I64(0)]).is_err());
    for (values, expected) in [
        (vec![], 0),
        (vec![i64::MIN; 3], 3 * i128::from(i64::MIN)),
        (vec![i64::MAX; 300_000], 300_000 * i128::from(i64::MAX)),
    ] {
        assert_eq!(
            host.call(sum as u32, vec![HostVal::VecI64(values)]),
            Ok(HostVal::I128(expected))
        );
    }
}

#[test]
fn every_handle_builtin_maps_onto_typed_handle_ops() {
    let table = std_host_table();
    let op = |name: &str| {
        table
            .ops
            .iter()
            .find(|o| o.name == name)
            .unwrap_or_else(|| panic!("`{name}` is not in the table"))
    };
    for (path, ops) in HANDLE_LOWERED {
        let sig = BUILTIN_FNS
            .iter()
            .find(|s| s.path == *path)
            .unwrap_or_else(|| panic!("{path} is not a builtin"));
        let params: Vec<Option<HostTy>> = sig.params.iter().map(|p| handle_kind(p)).collect();
        let first = op(ops[0]);
        // One step: same parameters and result kind as the checker's.
        // Two steps: the first operation takes the same parameters.
        assert_eq!(
            params,
            first.params.iter().copied().map(Some).collect::<Vec<_>>(),
            "parameters of `{path}`"
        );
        if ops.len() == 1 {
            assert_eq!(
                handle_kind(if path.ends_with("_async") {
                    sig.ret
                        .strip_prefix("Future<")
                        .unwrap()
                        .strip_suffix('>')
                        .unwrap()
                } else {
                    sig.ret
                }),
                Some(first.ret),
                "result of `{path}`"
            );
        } else {
            assert_eq!(first.ret, HostTy::Bool, "`{path}`: readiness first");
            assert!(op(ops[1])
                .params
                .iter()
                .all(|p| matches!(p, HostTy::Handle(_))));
        }
    }
    // Every handle kind has its drop, and every operation of the table is
    // either a classic one or a member of the handle family.
    for k in Opaque::ALL {
        let d = op(&drop_op_name(k));
        assert_eq!(d.params, [HostTy::Handle(k)]);
        assert_eq!(d.ret, HostTy::Unit);
    }
    for o in &table.ops {
        let mentions_handle = o
            .params
            .iter()
            .chain([&o.ret])
            .any(|t| matches!(t, HostTy::Handle(_)));
        assert!(
            !mentions_handle || is_handle_op(&o.name),
            "`{}` takes or returns a handle outside the handle family",
            o.name
        );
    }
}

#[test]
fn v3_appends_the_handle_operations_without_reindexing() {
    let v2 = std_host_table_v2();
    let v3 = std_host_table_v3();
    assert_eq!(v3.version, "ravum-std-host-3");
    assert_eq!(v3.ops[..v2.ops.len()], v2.ops);
    assert!(v3.ops[v2.ops.len()..].iter().all(|o| is_handle_op(&o.name)));
    let mut legacy = StdHost::legacy_v2(vec![]);
    assert_eq!(legacy.table(), &v2);
    // An index past v2 is not an operation of the v2 host.
    assert!(legacy.call(v2.ops.len() as u32, vec![]).is_err());
}

#[test]
fn http_preserves_the_v3_prefix() {
    let v3 = std_host_table_v3();
    let current = std_host_table();
    assert_eq!(current.version, "ravum-std-host-9");
    let v8 = ravum_lang_ir::ir::std_host_table_v8();
    assert_eq!(v8.version, "ravum-std-host-8");
    assert_eq!(StdHost::legacy_v8(vec![]).table(), &v8);
    assert_eq!(&current.ops[..v8.ops.len()], v8.ops);
    let v7 = ravum_lang_ir::ir::std_host_table_v7();
    assert_eq!(v7.version, "ravum-std-host-7");
    assert_eq!(StdHost::legacy_v7(vec![]).table(), &v7);
    assert_eq!(&current.ops[..v7.ops.len()], v7.ops);
    let v6 = ravum_lang_ir::ir::std_host_table_v6();
    assert_eq!(v6.version, "ravum-std-host-6");
    assert_eq!(StdHost::legacy_v6(vec![]).table(), &v6);
    assert_eq!(&current.ops[..v6.ops.len()], v6.ops);
    let v5 = ravum_lang_ir::ir::std_host_table_v5();
    assert_eq!(v5.version, "ravum-std-host-5");
    assert_eq!(StdHost::legacy_v5(vec![]).table(), &v5);
    assert_eq!(&current.ops[..v5.ops.len()], v5.ops);
    assert_eq!(&current.ops[..v3.ops.len()], v3.ops);
    assert_eq!(StdHost::legacy_v3(vec![]).table(), &v3);
}

#[test]
fn pending_accept_rechecks_the_generation_after_slot_reuse() {
    use ravum_lang_ir::handles::IoCall;
    use std::task::Poll;

    let mut host = StdHost::new(vec![]);
    let op = |name: &str| {
        host.table()
            .ops
            .iter()
            .position(|o| o.name == name)
            .unwrap() as u32
    };
    let listen = op("std::net::listen");
    let accept = op("std::net::accept_async");
    let release = op(&drop_op_name(Opaque::TcpListener));
    let bind = |host: &mut StdHost| {
        host.call(listen, vec![HostVal::Str("127.0.0.1:0".into())])
            .unwrap()
    };
    let old = bind(&mut host);
    let args = [old.clone()];
    let mut io = IoCall::default();
    assert!(matches!(
        host.poll_call(accept, &args, &mut io),
        Poll::Pending
    ));
    host.call(release, vec![old.clone()]).unwrap();
    let replacement = bind(&mut host);
    assert_ne!(old, replacement);
    assert!(matches!(
        host.poll_call(accept, &args, &mut io),
        Poll::Ready(Err(_))
    ));
    assert!(host.take_fault().unwrap().contains("released"));
    host.call(release, vec![replacement]).unwrap();
}
