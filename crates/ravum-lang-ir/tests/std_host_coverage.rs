//! UI-D30, decision D1a (2026-12-06): the typed host table is the **only**
//! way IR code reaches the system. This guard classifies every builtin of
//! the checker whose effects touch the system (`io`, `fs`, `net`, `thread`,
//! `async`): each one is either an operation of the standard host table with
//! the same signature, a dedicated IR construct, or refused by design with a
//! named reason. A new system builtin fails this test until someone decides
//! where it goes — it can never slip past the table silently.

use ravum_lang_ir::interp::{Host, HostVal, StdHost};
use ravum_lang_ir::ir::{std_host_table, std_host_table_v1, HostTy};
use ravum_lang_sema::builtins::BUILTIN_FNS;
use ravum_lang_sema::facts::Effect;

/// Dedicated IR constructs (not host operations).
const IR_CONSTRUCTS: &[(&str, &str)] = &[
    ("std::io::print", "Inst::Print"),
    ("std::io::println", "Inst::Print"),
    ("std::io::eprintln", "Inst::Print"),
    ("std::process::exit", "Term::Exit (IR 1.22)"),
];

/// Module prefixes the IR refuses by design, with the decision behind it.
const REFUSED: &[(&str, &str)] = &[
    ("std::thread::", "D1b: no thread in the IR"),
    ("std::sync::", "D1b: no shared-memory concurrency in the IR"),
    (
        "std::net::",
        "unbounded network waits, outside the table for now",
    ),
    ("std::http::", "built on std::net"),
    (
        "std::task::",
        "async runtime (opaque `Future`), outside Core IR",
    ),
];

fn touches_system(effects: &[Effect]) -> bool {
    effects.iter().any(|e| {
        matches!(
            e,
            Effect::Io | Effect::Fs | Effect::Net | Effect::Thread | Effect::Async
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
        let in_table = table.ops.iter().any(|op| op.name == sig.path);
        let construct = IR_CONSTRUCTS.iter().any(|(p, _)| *p == sig.path);
        let refused = REFUSED.iter().any(|(p, _)| sig.path.starts_with(p));
        match (in_table, construct, refused) {
            (true, false, false) | (false, true, false) | (false, false, true) => {}
            _ => unclassified.push(format!(
                "{} (table {in_table}, construct {construct}, refused {refused})",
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
    let v2 = std_host_table();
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
