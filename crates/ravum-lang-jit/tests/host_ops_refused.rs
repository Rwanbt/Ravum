//! IR v1.20 (UI-D30), lot c: the JIT executes host operations through the
//! run's host, with the interpreter's exact contract (table equality before
//! the first instruction, failure as a value, a lying host is a fault). The
//! hot-swap engine runs them in an on-demand entry with the editor's host;
//! a real-time entry still refuses them by name (INV-05).

use ravum_lang_ir::interp::{run_with_host, Host, HostVal, RunOutcome};
use ravum_lang_ir::ir::*;
use ravum_lang_jit::hot::HotEngine;
use ravum_lang_jit::DEFAULT_FUEL;

fn table() -> HostTable {
    HostTable {
        scheduler: false,
        version: "t".into(),
        ops: vec![
            HostOpSig {
                name: "args".into(),
                params: vec![],
                ret: HostTy::StrVec,
            },
            HostOpSig {
                name: "scale".into(),
                params: vec![HostTy::I64, HostTy::F64, HostTy::Str],
                ret: HostTy::F64,
            },
        ],
    }
}

/// `args()` then `scale(len, 2.5, args[1])`; prints the length, the result
/// (or the error message) and the second argument.
fn module() -> Module {
    // 0 ok, 1 argv, 2 msg, 3 len(u64), 4 n(i64), 5 x(f64), 6 ok2, 7 y(f64),
    // 8 msg2, 9 one(u64), 10 second(obj)
    let insts = vec![
        Inst::HostOpCall {
            holds_thread: false,
            op: 0,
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
        Inst::Cast {
            dst: 4,
            from: Ty::U64,
            to: Ty::I64,
            src: 3,
        },
        Inst::Const {
            dst: 5,
            value: Const::F64Bits(2.5f64.to_bits()),
        },
        Inst::Const {
            dst: 9,
            value: Const::Int {
                ty: Ty::U64,
                value: 1,
            },
        },
        Inst::Heap {
            dst: Some(10),
            op: HeapOp::VecGet,
            a: Some(1),
            b: Some(9),
        },
        Inst::HostOpCall {
            holds_thread: false,
            op: 1,
            args: vec![4, 5, 10],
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
    ];
    let on_ok = vec![
        Inst::Print {
            stream: Stream::Stdout,
            arg: PrintArg::Value {
                ty: Ty::F64,
                src: 7,
            },
        },
        Inst::Print {
            stream: Stream::Stdout,
            arg: PrintArg::Text(" ".into()),
        },
        Inst::Print {
            stream: Stream::Stdout,
            arg: PrintArg::Obj(10),
        },
    ];
    let on_err = vec![
        Inst::Print {
            stream: Stream::Stdout,
            arg: PrintArg::Text("err: ".into()),
        },
        Inst::Print {
            stream: Stream::Stdout,
            arg: PrintArg::Obj(8),
        },
    ];
    Module {
        version: IR_VERSION.into(),
        functions: vec![Function {
            name: "main".into(),
            params: 0,
            ret: Ty::Unit,
            locals: vec![
                Ty::Bool,
                Ty::Obj,
                Ty::Obj,
                Ty::U64,
                Ty::I64,
                Ty::F64,
                Ty::Bool,
                Ty::F64,
                Ty::Obj,
                Ty::U64,
                Ty::Obj,
            ],
            blocks: vec![
                Block {
                    insts,
                    term: Term::Branch {
                        cond: 6,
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

struct Fake {
    table: HostTable,
    argv: Vec<String>,
    fail: bool,
    lie: bool,
    calls: Vec<(u32, Vec<HostVal>)>,
}

impl Fake {
    fn new(argv: &[&str]) -> Self {
        Fake {
            table: table(),
            argv: argv.iter().map(|s| s.to_string()).collect(),
            fail: false,
            lie: false,
            calls: vec![],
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
            (0, []) => Ok(HostVal::StrVec(self.argv.clone())),
            (1, _) if self.lie => Ok(HostVal::Bool(true)),
            (1, _) if self.fail => Err(format!("refusé é😀 #{}", self.calls.len())),
            (1, [HostVal::I64(n), HostVal::F64(x), HostVal::Str(_)]) => {
                Ok(HostVal::F64(*n as f64 * x))
            }
            _ => Err("bad call".into()),
        }
    }
}

fn both(m: &Module, mk: impl Fn() -> Fake) -> ((String, String), (String, String), Fake) {
    let mut hi = mk();
    let (ri, oi) = run_with_host(m, "main", 1_000_000, &mut hi);
    let mut hj = mk();
    let compiled = ravum_lang_jit::compile(m).unwrap();
    let (rj, oj) = compiled.run_with_host("main", DEFAULT_FUEL, &mut hj);
    assert_eq!(hi.calls, hj.calls, "both engines make the same host calls");
    ((ri.render(), oi.stdout), (rj.render(), oj.stdout), hj)
}

#[test]
fn the_jit_runs_host_operations_byte_for_byte_like_the_interpreter() {
    let m = module();
    m.validate().unwrap();
    let (i, j, host) = both(&m, || Fake::new(&["prog", "é😀 arg", "x"]));
    assert_eq!(i, j);
    assert_eq!(j.0, "value () ()");
    assert_eq!(j.1, "3 7.5 é😀 arg");
    assert_eq!(
        host.calls[1],
        (
            1,
            vec![
                HostVal::I64(3),
                HostVal::F64(2.5),
                HostVal::Str("é😀 arg".into())
            ]
        )
    );
}

#[test]
fn a_host_failure_is_the_same_value_on_both_engines() {
    let m = module();
    let (i, j, _) = both(&m, || {
        let mut f = Fake::new(&["prog", "a"]);
        f.fail = true;
        f
    });
    assert_eq!(i, j);
    assert_eq!(j.1, "2 err: refusé é😀 #2");
}

#[test]
fn a_lying_host_is_a_fault_on_both_engines() {
    let m = module();
    let (i, j, _) = both(&m, || {
        let mut f = Fake::new(&["prog", "a"]);
        f.lie = true;
        f
    });
    assert!(i.0.starts_with("fault"), "{}", i.0);
    assert!(j.0.starts_with("fault"), "{}", j.0);
    assert_eq!(j.1, "", "nothing printed after the lie");
}

#[test]
fn the_jit_refuses_to_run_without_the_right_host() {
    let m = module();
    let compiled = ravum_lang_jit::compile(&m).unwrap();
    let (r, out) = compiled.run_with_output("main", DEFAULT_FUEL);
    assert!(
        matches!(&r, RunOutcome::Fault(s) if s.contains("no host")),
        "{}",
        r.render()
    );
    assert_eq!(out.stdout, "");
    let mut other = Fake::new(&["p", "a"]);
    other.table.version = "t2".into();
    let (r, _) = compiled.run_with_host("main", DEFAULT_FUEL, &mut other);
    assert!(matches!(&r, RunOutcome::Fault(s) if s.contains("host table mismatch")));
    assert!(other.calls.is_empty(), "host called despite the mismatch");
}

#[test]
fn the_hot_engine_runs_host_operations_in_an_on_demand_entry() {
    let m = module();
    let (engine, mut runner) = HotEngine::start(&m, "main").unwrap();
    assert_eq!(engine.host_ops(), m.host.as_ref());
    let mut host = Fake::new(&["prog", "é😀 arg", "x"]);
    let (r, out) = runner.run_nullary_with_host(engine.messages(), engine.host_ops(), &mut host);
    assert_eq!(r.render(), "value () ()");
    assert_eq!(out.stdout, "3 7.5 é😀 arg");
    // Wrong table: refused before any call.
    let mut other = Fake::new(&["p", "a"]);
    other.table.version = "t2".into();
    let (r, _) = runner.run_nullary_with_host(engine.messages(), engine.host_ops(), &mut other);
    assert!(matches!(&r, RunOutcome::Fault(s) if s.contains("host table mismatch")));
    assert!(other.calls.is_empty());
    // No host: the host call stops the run (fail-closed), nothing printed.
    let (r, out) = runner.run_nullary_with_output(engine.messages());
    assert!(
        matches!(&r, RunOutcome::Fault(s) if s.contains("no host")),
        "{}",
        r.render()
    );
    assert_eq!(out.stdout, "");
}

#[test]
fn a_real_time_entry_still_refuses_host_operations_by_name() {
    // INV-05: `fn gain(x: f64) -> f64` reaching a host call never runs on
    // the audio thread: refused at start, naming the operation.
    let mut m = module();
    m.functions.push(Function {
        name: "gain".into(),
        params: 1,
        ret: Ty::F64,
        locals: vec![Ty::F64, Ty::Bool, Ty::Obj, Ty::Obj],
        blocks: vec![Block {
            insts: vec![Inst::HostOpCall {
                holds_thread: false,
                op: 0,
                args: vec![],
                ok: 1,
                value: Some(2),
                message: 3,
            }],
            term: Term::Return(Some(0)),
        }],
        stack: vec![],
        state_param: None,
        state_result: false,
        migrate_param: false,
        lines: Default::default(),
    });
    m.validate().unwrap();
    let err = match HotEngine::start(&m, "gain") {
        Ok(_) => panic!("a real-time entry accepted host operations"),
        Err(e) => format!("{e:?}"),
    };
    assert!(
        err.contains("host operations are not supported by the JIT yet: `args`"),
        "{err}"
    );
}
