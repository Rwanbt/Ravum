//! IR v1.23 (DEC-1220-1): typed opaque handles. A handle of one kind is
//! never accepted for another — statically by `Module::validate`, and at run
//! time by the host, which checks the kind tag and generation of every word
//! it receives. Misuse stops the run (a fault), never yields a value; a
//! real-time entry refuses handle operations by name (INV-05).

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, Host, HostVal, StdHost, DEFAULT_STEPS};
use ravum_lang_ir::ir::*;
use ravum_lang_jit::hot::HotEngine;

const CHANNEL: &str = r#"use std::io;
use std::sync;
fn main() -> () effects(io, thread, alloc) {
    let c: Channel<i64> = sync::channel();
    let tx: Sender<i64> = sync::sender(&c);
    let rx: Receiver<i64> = sync::receiver(c);
    io::println(if sync::send(&tx, 7) { "sent" } else { "closed" });
    drop(tx);
    match sync::recv(&rx) {
        Some(v) => io::println(v.to_string().as_str()),
        None => io::println("none"),
    }
    match sync::recv(&rx) {
        Some(v) => io::println(v.to_string().as_str()),
        None => io::println("none"),
    }
}
"#;

fn op_index(m: &Module, name: &str) -> u32 {
    m.host
        .as_ref()
        .unwrap()
        .ops
        .iter()
        .position(|o| o.name == name)
        .unwrap() as u32
}

/// The first call of operation `name` in `main`: (block, instruction).
fn find_call(m: &Module, name: &str) -> (usize, usize) {
    let op = op_index(m, name);
    let f = m.functions.iter().find(|f| f.name == "main").unwrap();
    for (b, blk) in f.blocks.iter().enumerate() {
        for (i, inst) in blk.insts.iter().enumerate() {
            if matches!(inst, Inst::HostOpCall { op: o, .. } if *o == op) {
                return (b, i);
            }
        }
    }
    panic!("no call of {name}");
}

#[test]
fn the_channel_program_runs_the_same_on_both_engines() {
    let m = compile_source(CHANNEL).unwrap();
    let mut host = StdHost::new(vec![]);
    let (r, out) = run_with_host(&m, "main", DEFAULT_STEPS, &mut host);
    assert_eq!(out.stdout, "sent\n7\nnone\n");
    let mut host = StdHost::new(vec![]);
    let (rj, jout) = ravum_lang_jit::compile(&m).unwrap().run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut host,
    );
    assert_eq!(jout.stdout, out.stdout);
    assert_eq!(rj.render(), r.render());
}

#[test]
fn a_mistyped_handle_operand_is_refused_before_running() {
    let m = compile_source(CHANNEL).unwrap();
    let (b, i) = find_call(&m, "std::sync::recv_ready");
    let main = m.functions.iter().position(|f| f.name == "main").unwrap();
    // A string handle presented as the receiver.
    let mut forged = m.clone();
    let f = &mut forged.functions[main];
    let text = f.locals.len() as Local;
    f.locals.push(Ty::Obj);
    let Inst::HostOpCall { args, .. } = &mut f.blocks[b].insts[i] else {
        unreachable!()
    };
    args[0] = text;
    let err = forged.validate().unwrap_err();
    assert!(
        err.contains("mistyped argument of host operation `std::sync::recv_ready`"),
        "{err}"
    );
    assert!(Module::from_json(&forged.to_json()).is_err());
    // A handle of another kind (the sender) presented as the receiver.
    let mut forged = m.clone();
    let f = &mut forged.functions[main];
    let sender = f
        .locals
        .iter()
        .position(|t| *t == Ty::Handle(Opaque::SenderI64))
        .unwrap() as Local;
    let Inst::HostOpCall { args, .. } = &mut f.blocks[b].insts[i] else {
        unreachable!()
    };
    args[0] = sender;
    let err = forged.validate().unwrap_err();
    assert!(err.contains("mistyped argument"), "{err}");
    // And no arithmetic, comparison or cast reaches a handle.
    assert!(!bin_op_accepts(BinOp::Add, Ty::Handle(Opaque::TcpStream)));
    assert!(!bin_op_accepts(BinOp::Eq, Ty::Handle(Opaque::TcpStream)));
    assert!(!cast_accepts(Ty::Handle(Opaque::TcpStream), Ty::U64));
    assert!(!cast_accepts(Ty::U64, Ty::Handle(Opaque::TcpStream)));
    assert!(!cast_accepts(
        Ty::Handle(Opaque::SenderI64),
        Ty::Handle(Opaque::ReceiverI64)
    ));
}

#[test]
fn the_host_checks_the_kind_and_life_of_every_handle_word() {
    let table = std_host_table();
    let idx = |n: &str| table.ops.iter().position(|o| o.name == n).unwrap() as u32;
    let mut host = StdHost::new(vec![]);
    let Ok(HostVal::Handle(Opaque::ChannelI64, c)) = host.call(idx("std::sync::channel"), vec![])
    else {
        panic!()
    };
    assert_eq!(host.take_fault(), None);
    let Ok(HostVal::Handle(Opaque::SenderI64, tx)) = host.call(
        idx("std::sync::sender"),
        vec![HostVal::Handle(Opaque::ChannelI64, c)],
    ) else {
        panic!()
    };
    // The sender's word declared as a receiver: refused by its tag.
    let _ = host.call(
        idx("std::sync::recv_ready"),
        vec![HostVal::Handle(Opaque::ReceiverI64, tx)],
    );
    let fault = host.take_fault().unwrap();
    assert!(
        fault.contains("handle confusion: Sender<i64> presented as `Receiver<i64>`"),
        "{fault}"
    );
    // A heap string handle (a small object index) presented as a channel end.
    let _ = host.call(
        idx("std::sync::send"),
        vec![HostVal::Handle(Opaque::SenderI64, 3), HostVal::I64(1)],
    );
    let fault = host.take_fault().unwrap();
    assert!(
        fault.contains("a value that is not a handle presented as `Sender<i64>`"),
        "{fault}"
    );
    // A released handle stays unusable, even once its slot is reused.
    let drop_sender = idx(&drop_op_name(Opaque::SenderI64));
    assert_eq!(
        host.call(drop_sender, vec![HostVal::Handle(Opaque::SenderI64, tx)]),
        Ok(HostVal::Unit)
    );
    assert_eq!(host.take_fault(), None);
    let Ok(HostVal::Handle(_, again)) = host.call(
        idx("std::sync::sender"),
        vec![HostVal::Handle(Opaque::ChannelI64, c)],
    ) else {
        panic!()
    };
    assert_eq!(again & 0xFFFF_FFFF, tx & 0xFFFF_FFFF, "slot reused");
    assert_ne!(again, tx, "with a new generation");
    let _ = host.call(
        idx("std::sync::send"),
        vec![HostVal::Handle(Opaque::SenderI64, tx), HostVal::I64(1)],
    );
    let fault = host.take_fault().unwrap();
    assert!(
        fault.contains("use of a released `Sender<i64>` handle"),
        "{fault}"
    );
    let _ = host.call(drop_sender, vec![HostVal::Handle(Opaque::SenderI64, tx)]);
    assert!(host.take_fault().is_some(), "double drop");
}

#[test]
fn a_forged_handle_stops_both_engines_without_a_value() {
    // The receiver local overwritten by the sender's word through memory
    // (an IR type check cannot see a store/load round trip): the host
    // refuses the tag, and neither engine prints what follows.
    let m = compile_source(CHANNEL).unwrap();
    let (b, i) = find_call(&m, "std::sync::recv_ready");
    let main = m.functions.iter().position(|f| f.name == "main").unwrap();
    let mut forged = m.clone();
    let f = &mut forged.functions[main];
    let sender = f
        .locals
        .iter()
        .position(|t| *t == Ty::Handle(Opaque::SenderI64))
        .unwrap() as Local;
    let Inst::HostOpCall { args, .. } = &f.blocks[b].insts[i] else {
        unreachable!()
    };
    let receiver = args[0];
    let slot = f.stack.len() as u32;
    f.stack.push(StackSlot { size: 8, align: 8 });
    let addr = f.locals.len() as Local;
    f.locals.push(Ty::Ptr);
    let forge = [
        Inst::StackAddr { dst: addr, slot },
        Inst::Store {
            ty: Ty::Handle(Opaque::SenderI64),
            addr,
            offset: 0,
            src: sender,
        },
        Inst::Load {
            dst: receiver,
            ty: Ty::Handle(Opaque::ReceiverI64),
            addr,
            offset: 0,
        },
    ];
    for (k, inst) in forge.into_iter().enumerate() {
        f.blocks[b].insts.insert(i + k, inst);
    }
    forged.validate().unwrap();
    let mut host = StdHost::new(vec![]);
    let (r, out) = run_with_host(&forged, "main", DEFAULT_STEPS, &mut host);
    let mut host = StdHost::new(vec![]);
    let (rj, jout) = ravum_lang_jit::compile(&forged).unwrap().run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut host,
    );
    for (r, out) in [(r.render(), out.stdout), (rj.render(), jout.stdout)] {
        assert_eq!(out, "sent\n");
        assert!(
            r.contains("handle confusion: Sender<i64> presented as `Receiver<i64>`"),
            "{r}"
        );
    }
}

#[test]
fn a_real_time_entry_refuses_handle_operations_by_name() {
    // INV-05: an entry `fn gain(x: f64) -> f64` reaching `sync::send`.
    let mut m = compile_source(CHANNEL).unwrap();
    let send = op_index(&m, "std::sync::send");
    m.functions.push(Function {
        name: "gain".into(),
        params: 1,
        ret: Ty::F64,
        locals: vec![
            Ty::F64,
            Ty::Handle(Opaque::SenderI64),
            Ty::I64,
            Ty::Bool,
            Ty::Bool,
            Ty::Obj,
        ],
        blocks: vec![Block {
            insts: vec![Inst::HostOpCall {
                holds_thread: false,
                op: send,
                args: vec![1, 2],
                ok: 3,
                value: Some(4),
                message: 5,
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
        Ok(_) => panic!("a real-time entry accepted a handle operation"),
        Err(e) => format!("{e:?}"),
    };
    // The refusal is module-wide and names a handle operation.
    assert!(err.contains("`std::sync::"), "{err}");
    assert!(err.contains("INV-05"), "{err}");
}
