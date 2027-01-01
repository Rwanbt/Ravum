//! D6: the standard sum is a typed host call, not JIT arithmetic.

use ravum_lang_ir::interp::{run_with_host, Host, HostVal, RunOutcome, StdHost};
use ravum_lang_ir::ir::*;
use ravum_lang_jit::{compile, hot::HotEngine, DEFAULT_FUEL};

fn module(xs: &[i64], bad_handle: bool) -> Module {
    let mut insts = vec![Inst::Heap {
        dst: Some(0),
        op: if bad_handle {
            HeapOp::StrNew
        } else {
            HeapOp::VecNew
        },
        a: None,
        b: None,
    }];
    for &x in xs {
        insts.extend([
            Inst::Const {
                dst: 1,
                value: Const::Int {
                    ty: Ty::I64,
                    value: x as i128,
                },
            },
            Inst::Heap {
                dst: None,
                op: HeapOp::VecPush,
                a: Some(0),
                b: Some(1),
            },
        ]);
    }
    let table = std_host_table();
    let op = table
        .ops
        .iter()
        .position(|op| op.name == "std::math::sum_i64")
        .unwrap() as u32;
    insts.push(Inst::HostOpCall {
        holds_thread: false,
        op,
        args: vec![0],
        ok: 2,
        value: Some(3),
        message: 4,
    });
    Module {
        version: IR_VERSION.into(),
        functions: vec![Function {
            name: "sum".into(),
            params: 0,
            ret: Ty::I128,
            locals: vec![Ty::Obj, Ty::I64, Ty::Bool, Ty::I128, Ty::Obj],
            blocks: vec![Block {
                insts,
                term: Term::Return(Some(3)),
            }],
            stack: vec![],
            state_param: None,
            state_result: false,
            migrate_param: false,
            lines: Default::default(),
        }],
        state: None,
        migrate_from: None,
        host: Some(table),
    }
}

#[test]
fn exact_sum_crosses_both_word_boundaries() {
    for xs in [
        vec![],
        vec![i64::MAX; 3],
        vec![i64::MIN; 3],
        vec![i64::MAX, i64::MIN, 7],
    ] {
        let m = module(&xs, false);
        let (i, _) = run_with_host(&m, "sum", DEFAULT_FUEL, &mut StdHost::new(vec![]));
        let compiled = compile(&m).unwrap();
        let (j, _) = compiled.run_with_host("sum", DEFAULT_FUEL, &mut StdHost::new(vec![]));
        let expected = xs.into_iter().map(i128::from).sum::<i128>();
        assert_eq!(j.render(), format!("value i128 {expected}"));
        assert_eq!(j.render(), i.render());
    }
}

struct Liar {
    table: HostTable,
    calls: usize,
}

impl Host for Liar {
    fn retained_words(&self, _root: &mut dyn FnMut(u64)) {}
    fn table(&self) -> &HostTable {
        &self.table
    }

    fn call(&mut self, _: u32, args: Vec<HostVal>) -> Result<HostVal, String> {
        self.calls += 1;
        assert_eq!(args, vec![HostVal::VecI64(vec![-1])]);
        Ok(HostVal::I64(-1))
    }
}

#[test]
fn dispatch_refuses_missing_legacy_or_lying_host_and_bad_handles() {
    let m = module(&[-1], false);
    let compiled = compile(&m).unwrap();
    let (r, _) = compiled.run_with_output("sum", DEFAULT_FUEL);
    assert!(matches!(r, RunOutcome::Fault(s) if s.contains("no host")));
    let mut host = Liar {
        table: std_host_table_v1(),
        calls: 0,
    };
    let (r, _) = compiled.run_with_host("sum", DEFAULT_FUEL, &mut host);
    assert!(matches!(r, RunOutcome::Fault(s) if s.contains("host table mismatch")));
    assert_eq!(host.calls, 0);
    host.table = std_host_table();
    let (r, _) = compiled.run_with_host("sum", DEFAULT_FUEL, &mut host);
    assert!(matches!(r, RunOutcome::Fault(_)));
    assert_eq!(host.calls, 1);

    let malformed = compile(&module(&[], true)).unwrap();
    let (r, _) = malformed.run_with_host("sum", DEFAULT_FUEL, &mut host);
    assert!(matches!(r, RunOutcome::Fault(_)));
    assert_eq!(host.calls, 1, "bad vector handle reached the host");
}

#[test]
fn rt_entry_refuses_the_named_sum() {
    let mut m = module(&[], false);
    let f = &mut m.functions[0];
    f.params = 1;
    f.ret = Ty::F64;
    f.locals.push(Ty::F64);
    f.locals.rotate_right(1);
    let [Inst::Heap { dst, .. }, Inst::HostOpCall {
        args,
        ok,
        value,
        message,
        ..
    }] = f.blocks[0].insts.as_mut_slice()
    else {
        unreachable!()
    };
    *dst = Some(1);
    *args = vec![1];
    *ok = 3;
    *value = Some(4);
    *message = 5;
    f.blocks[0].term = Term::Return(Some(0));
    m.validate().unwrap();
    let err = match HotEngine::start(&m, "sum") {
        Ok(_) => panic!("real-time entry accepted the sum host operation"),
        Err(err) => format!("{err:?}"),
    };
    assert!(err.contains("`std::math::sum_i64`"), "{err}");
    assert!(err.contains("INV-05"), "{err}");
}
