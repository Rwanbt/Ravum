//! IR v1.20: until the JIT path for host operations lands with its own
//! three-engine oracle, the JIT refuses a module that calls one, by name,
//! instead of compiling it (fail-closed).

use ravum_lang_ir::ir::*;

#[test]
fn the_jit_refuses_host_operations_by_name() {
    let m = Module {
        version: IR_VERSION.into(),
        functions: vec![Function {
            name: "main".into(),
            params: 0,
            ret: Ty::Unit,
            locals: vec![Ty::Bool, Ty::Obj, Ty::Obj],
            blocks: vec![Block {
                insts: vec![Inst::HostOpCall {
                    op: 0,
                    args: vec![],
                    ok: 0,
                    value: Some(1),
                    message: 2,
                }],
                term: Term::Return(None),
            }],
            stack: vec![],
            state_param: None,
            state_result: false,
            migrate_param: false,
        }],
        state: None,
        migrate_from: None,
        host: Some(HostTable {
            version: "t".into(),
            ops: vec![HostOpSig {
                name: "args".into(),
                params: vec![],
                ret: HostTy::StrVec,
            }],
        }),
    };
    m.validate().unwrap();
    let err = match ravum_lang_jit::compile(&m) {
        Ok(_) => panic!("the JIT compiled a host operation"),
        Err(e) => e.to_string(),
    };
    assert!(
        err.contains("host operations are not supported by the JIT yet: `args` (in `main`)"),
        "{err}"
    );
}
