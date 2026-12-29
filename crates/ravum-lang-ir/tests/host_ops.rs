//! IR v1.20 (UI-D30, decisions D1a/D1c of 2026-12-06): typed host operations
//! through the application's single table. Positive runs on the reference
//! interpreter with a fake host; every malformed shape is refused by
//! validation; a missing or different host refuses the run; a host that
//! breaks its own table is a fault, never a silent value.

use ravum_lang_ir::interp::{run_with_host, run_with_output, Host, HostVal, RunOutcome};
use ravum_lang_ir::ir::*;

fn table() -> HostTable {
    HostTable {
        scheduler: false,
        version: "test-host-1".into(),
        ops: vec![
            // 0: read(path) -> text
            HostOpSig {
                name: "read".into(),
                params: vec![HostTy::Str],
                ret: HostTy::Str,
            },
            // 1: args() -> Vec<String>
            HostOpSig {
                name: "args".into(),
                params: vec![],
                ret: HostTy::StrVec,
            },
            // 2: scale(n, x) -> f64
            HostOpSig {
                name: "scale".into(),
                params: vec![HostTy::I64, HostTy::F64],
                ret: HostTy::F64,
            },
            // 3: log(text) -> ()
            HostOpSig {
                name: "log".into(),
                params: vec![HostTy::Str],
                ret: HostTy::Unit,
            },
        ],
    }
}

struct Fake {
    table: HostTable,
    calls: Vec<(u32, Vec<HostVal>)>,
    /// Kind of value `read` answers with (to test a lying host).
    lie: bool,
}

impl Fake {
    fn new() -> Self {
        Fake {
            table: table(),
            calls: vec![],
            lie: false,
        }
    }
}

impl Host for Fake {
    fn retained_words(&self, _root: &mut dyn FnMut(u64)) {}
    fn table(&self) -> &HostTable {
        &self.table
    }
    fn call(&mut self, op: u32, args: Vec<HostVal>) -> Result<HostVal, String> {
        self.calls.push((op, args.clone()));
        match (op, args.as_slice()) {
            (0, [HostVal::Str(p)]) if self.lie => Ok(HostVal::I64(p.len() as i64)),
            (0, [HostVal::Str(p)]) if p == "missing" => Err(format!("no such file: {p}")),
            (0, [HostVal::Str(p)]) => Ok(HostVal::Str(format!("contents of {p}"))),
            (1, []) => Ok(HostVal::StrVec(vec!["prog".into(), "é😀".into()])),
            (2, [HostVal::I64(n), HostVal::F64(x)]) => Ok(HostVal::F64(*n as f64 * x)),
            (3, [HostVal::Str(_)]) => Ok(HostVal::Unit),
            _ => Err("bad call".into()),
        }
    }
}

fn module(locals: Vec<Ty>, blocks: Vec<Block>) -> Module {
    Module {
        version: IR_VERSION.into(),
        functions: vec![Function {
            name: "main".into(),
            params: 0,
            ret: Ty::Unit,
            locals,
            blocks,
            stack: vec![],
            state_param: None,
            state_result: false,
            migrate_param: false,
            lines: Default::default(),
        }],
        state: None,
        migrate_from: None,
        host: Some(table()),
    }
}

fn println(arg: PrintArg) -> [Inst; 2] {
    [
        Inst::Print {
            stream: Stream::Stdout,
            arg,
        },
        Inst::Print {
            stream: Stream::Stdout,
            arg: PrintArg::Text("\n".into()),
        },
    ]
}

/// `read(path)`, then print the text on success or `err: <message>`.
fn read_program(path: &str) -> Module {
    // 0 path, 1 ok, 2 value, 3 message, 4 unit
    let entry = vec![
        Inst::HeapText {
            dst: 0,
            text: path.into(),
        },
        Inst::HostOpCall {
            holds_thread: false,
            op: 0,
            args: vec![0],
            ok: 1,
            value: Some(2),
            message: 3,
        },
    ];
    let on_ok = println(PrintArg::Obj(2)).to_vec();
    let mut on_err = vec![Inst::Print {
        stream: Stream::Stdout,
        arg: PrintArg::Text("err: ".into()),
    }];
    on_err.extend(println(PrintArg::Obj(3)));
    module(
        vec![Ty::Obj, Ty::Bool, Ty::Obj, Ty::Obj, Ty::Unit],
        vec![
            Block {
                insts: entry,
                term: Term::Branch {
                    cond: 1,
                    then_to: 1,
                    else_to: 2,
                },
            },
            Block {
                insts: on_ok,
                term: Term::Return(None),
            },
            Block {
                insts: on_err,
                term: Term::Return(None),
            },
        ],
    )
}

#[test]
fn a_host_operation_returns_text_to_the_program() {
    let m = read_program("a.txt");
    let mut host = Fake::new();
    let (r, out) = run_with_host(&m, "main", 10_000, &mut host);
    assert_eq!(r.render(), "value () ()");
    assert_eq!(out.stdout, "contents of a.txt\n");
    assert_eq!(host.calls, vec![(0, vec![HostVal::Str("a.txt".into())])]);
}

#[test]
fn a_host_failure_is_a_value_the_program_handles_not_a_panic() {
    let m = read_program("missing");
    let mut host = Fake::new();
    let (r, out) = run_with_host(&m, "main", 10_000, &mut host);
    assert_eq!(r.render(), "value () ()");
    assert_eq!(out.stdout, "err: no such file: missing\n");
}

#[test]
fn string_vectors_and_scalars_cross_by_contents() {
    // 0 ok, 1 argv, 2 msg, 3 len(u64), 4 n(i64), 5 x(f64), 6 ok2, 7 y(f64), 8 msg2, 9 first
    let insts = vec![
        Inst::HostOpCall {
            holds_thread: false,
            op: 1,
            args: vec![],
            ok: 0,
            value: Some(1),
            message: 2,
        },
        Inst::Heap {
            dst: Some(3),
            op: HeapOp::VecLen,
            a: Some(1),
            b: None,
        },
        Inst::Const {
            dst: 4,
            value: Const::Int {
                ty: Ty::I64,
                value: 3,
            },
        },
        Inst::Const {
            dst: 5,
            value: Const::F64Bits(2.5f64.to_bits()),
        },
        Inst::HostOpCall {
            holds_thread: false,
            op: 2,
            args: vec![4, 5],
            ok: 6,
            value: Some(7),
            message: 8,
        },
        Inst::Print {
            stream: Stream::Stdout,
            arg: PrintArg::Value {
                ty: Ty::U64,
                src: 3,
            },
        },
        Inst::Print {
            stream: Stream::Stdout,
            arg: PrintArg::Text(" ".into()),
        },
        Inst::Print {
            stream: Stream::Stdout,
            arg: PrintArg::Value {
                ty: Ty::F64,
                src: 7,
            },
        },
    ];
    let m = module(
        vec![
            Ty::Bool,
            Ty::Obj,
            Ty::Obj,
            Ty::U64,
            Ty::I64,
            Ty::F64,
            Ty::Bool,
            Ty::F64,
            Ty::Obj,
        ],
        vec![Block {
            insts,
            term: Term::Return(None),
        }],
    );
    let mut host = Fake::new();
    let (r, out) = run_with_host(&m, "main", 10_000, &mut host);
    assert_eq!(r.render(), "value () ()");
    assert_eq!(out.stdout, "2 7.5");
    assert_eq!(host.calls[1], (2, vec![HostVal::I64(3), HostVal::F64(2.5)]));
}

#[test]
fn a_module_with_host_operations_never_runs_without_its_host() {
    let m = read_program("a.txt");
    let (r, out) = run_with_output(&m, "main", 10_000);
    assert!(
        matches!(&r, RunOutcome::Fault(s) if s.contains("no host")),
        "{}",
        r.render()
    );
    assert_eq!(out.stdout, "");
}

#[test]
fn a_host_with_a_different_table_is_refused_before_the_first_instruction() {
    let m = read_program("a.txt");
    let mut host = Fake::new();
    host.table.version = "test-host-2".into();
    let (r, _) = run_with_host(&m, "main", 10_000, &mut host);
    assert!(
        matches!(&r, RunOutcome::Fault(s) if s.contains("host table mismatch")),
        "{}",
        r.render()
    );
    assert!(host.calls.is_empty(), "the host was called anyway");

    // Same version, different signature: still refused.
    let mut host = Fake::new();
    host.table.ops[0].ret = HostTy::I64;
    let (r, _) = run_with_host(&m, "main", 10_000, &mut host);
    assert!(matches!(&r, RunOutcome::Fault(s) if s.contains("mismatch")));
    assert!(host.calls.is_empty());
}

#[test]
fn a_host_that_breaks_its_own_table_is_a_fault_not_a_value() {
    let m = read_program("a.txt");
    let mut host = Fake::new();
    host.lie = true;
    let (r, out) = run_with_host(&m, "main", 10_000, &mut host);
    assert!(
        matches!(&r, RunOutcome::Fault(s) if s.contains("declared Str")),
        "{}",
        r.render()
    );
    assert_eq!(out.stdout, "");
}

fn call_block(call: Inst) -> Vec<Block> {
    vec![Block {
        insts: vec![
            Inst::HeapText {
                dst: 0,
                text: "p".into(),
            },
            call,
        ],
        term: Term::Return(None),
    }]
}

#[test]
fn validation_refuses_every_malformed_host_call() {
    let locals = vec![Ty::Obj, Ty::Bool, Ty::Obj, Ty::Obj, Ty::I64];
    let call = |op, args: Vec<Local>, ok, value: Option<Local>, message| Inst::HostOpCall {
        holds_thread: false,
        op,
        args,
        ok,
        value,
        message,
    };
    let cases: Vec<(&str, Module)> = vec![
        (
            "unknown host operation",
            module(locals.clone(), call_block(call(9, vec![0], 1, Some(2), 3))),
        ),
        (
            "takes 1 argument",
            module(locals.clone(), call_block(call(0, vec![], 1, Some(2), 3))),
        ),
        (
            "mistyped argument",
            module(locals.clone(), call_block(call(0, vec![4], 1, Some(2), 3))),
        ),
        (
            "mistyped result",
            // Result into an `i64` local.
            module(locals.clone(), call_block(call(0, vec![0], 1, Some(4), 3))),
        ),
        (
            "mistyped result",
            // A `Unit` operation with a value destination.
            module(locals.clone(), call_block(call(3, vec![0], 1, Some(2), 3))),
        ),
        (
            "mistyped result",
            // A text operation without a value destination.
            module(locals.clone(), call_block(call(0, vec![0], 1, None, 3))),
        ),
        (
            "mistyped result",
            // `ok` is not a bool.
            module(locals.clone(), call_block(call(0, vec![0], 2, Some(2), 3))),
        ),
        (
            "out of range",
            module(locals.clone(), call_block(call(0, vec![0], 1, Some(2), 77))),
        ),
        ("without a host table", {
            let mut m = module(locals.clone(), call_block(call(0, vec![0], 1, Some(2), 3)));
            m.host = None;
            m
        }),
        ("unit parameter", {
            let mut m = module(locals.clone(), call_block(call(0, vec![0], 1, Some(2), 3)));
            m.host.as_mut().unwrap().ops[3].params = vec![HostTy::Unit];
            m
        }),
        ("without a version", {
            let mut m = module(locals.clone(), call_block(call(0, vec![0], 1, Some(2), 3)));
            m.host.as_mut().unwrap().version.clear();
            m
        }),
    ];
    for (want, m) in cases {
        let err = m.validate().expect_err(want);
        assert!(err.contains(want), "expected `{want}`, got `{err}`");
        // A forged module is refused on the wire too.
        assert!(Module::from_json(&m.to_json()).is_err(), "{want}");
        // And never runs, even with the right host.
        let mut host = Fake::new();
        let (r, _) = run_with_host(&m, "main", 10_000, &mut host);
        assert!(matches!(r, RunOutcome::Fault(_)), "{want}: {}", r.render());
        assert!(host.calls.is_empty(), "{want}: host called");
    }
}

#[test]
fn the_host_table_survives_the_wire_and_is_versioned() {
    let m = read_program("a.txt");
    m.validate().unwrap();
    let back = Module::from_json(&m.to_json()).unwrap();
    assert_eq!(back, m);
    assert_eq!(IR_VERSION, "ravum-ir-1.29");
    // A module from before the table exists still parses (no table).
    let mut old = m.clone();
    old.host = None;
    old.functions[0].blocks = vec![Block {
        insts: vec![],
        term: Term::Return(None),
    }];
    let json = old.to_json().replace(",\"host\":null", "");
    assert!(!json.contains("host"));
    assert_eq!(Module::from_json(&json).unwrap().host, None);
}

#[test]
fn a_host_call_counts_as_io_so_real_time_modules_refuse_it() {
    let call = Inst::HostOpCall {
        holds_thread: false,
        op: 0,
        args: vec![0],
        ok: 1,
        value: Some(2),
        message: 3,
    };
    assert!(call.touches_heap_or_io());
}
