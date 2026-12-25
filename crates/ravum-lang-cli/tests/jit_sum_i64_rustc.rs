//! Decision D6 (2026-12-08), STD-6.9: `math::sum_i64(&v) -> i128` is an
//! exact sum. The publication runtime and the standard host may sum large
//! vectors in parallel (no thread in the program, D6). The three engines print
//! the same bytes, including sums beyond `i64` and 300,000 elements.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{
    run_with_host, run_with_output, Host, HostVal, RunOutcome, StdHost, DEFAULT_STEPS,
};
use ravum_lang_ir::ir::{HostTable, HostTy, Inst};
use ravum_lang_jit::{compile, refuse_host_ops, DEFAULT_FUEL};

const SUM_OP: &str = "std::math::sum_i64";

const SOURCE: &str = r#"use std::io;
use std::math;
fn main() -> () effects(io, alloc) {
    let empty: Vec<i64> = Vec::new();
    io::println(&math::sum_i64(&empty).to_string());
    let mut edge: Vec<i64> = Vec::new();
    edge.push(9223372036854775807);
    edge.push(9223372036854775807);
    edge.push(-9223372036854775807 - 1);
    edge.push(-1);
    edge.push(9223372036854775807);
    io::println(&math::sum_i64(&edge).to_string());
    let mut big: Vec<i64> = Vec::new();
    let mut i: i64 = 0;
    while i < 300000 {
        if i % 3 == 0 {
            big.push(9223372036854775807 - i);
        } else {
            big.push(0 - i * 7);
        }
        i = i + 1;
    }
    io::println(&big.len().to_string());
    io::println(&math::sum_i64(&big).to_string());
}
"#;

fn expected() -> String {
    let edge: i128 = 3 * i64::MAX as i128 + i64::MIN as i128 - 1;
    let big: i128 = (0..300_000i64)
        .map(|i| {
            if i % 3 == 0 {
                (i64::MAX - i) as i128
            } else {
                -(i as i128) * 7
            }
        })
        .sum();
    format!("0\n{edge}\n300000\n{big}\n")
}

#[test]
fn sum_i64_is_exact_and_byte_identical_on_three_engines() {
    let want = expected();
    let dir = std::env::temp_dir().join(format!("rv-sum-i64-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"sumi64\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), SOURCE).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "rustc path failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        want,
        "rustc (parallel)"
    );

    let ir = compile_source(SOURCE).unwrap();
    let table = ir.host.as_ref().expect("sum requires the standard host");
    assert_eq!(table.version, "ravum-std-host-7");
    let (sum_op, sig) = table
        .ops
        .iter()
        .enumerate()
        .find(|(_, sig)| sig.name == SUM_OP)
        .expect("sum must be in the standard host table");
    assert_eq!(sig.params, [HostTy::VecI64]);
    assert_eq!(sig.ret, HostTy::I128);
    assert_eq!(
        ir.functions
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .filter(|inst| matches!(inst, Inst::HostOpCall { op, .. } if *op as usize == sum_op))
            .count(),
        3,
        "each source sum must cross the host boundary"
    );
    let (i, iout) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut StdHost::new(vec![]));
    let (j, jout) =
        compile(&ir)
            .unwrap()
            .run_with_host("main", DEFAULT_FUEL, &mut StdHost::new(vec![]));
    assert_eq!(i.render(), "value () ()");
    assert_eq!(j.render(), "value () ()");
    assert_eq!(iout.stdout, want, "interpreter");
    assert_eq!(jout.stdout, want, "JIT");
    let (engine, mut runner) = ravum_lang_jit::hot::HotEngine::start(&ir, "main").unwrap();
    let (hot, hotout) = runner.run_nullary_with_host(
        engine.messages(),
        engine.host_ops(),
        &mut StdHost::new(vec![]),
    );
    assert_eq!(hot.render(), "value () ()");
    assert_eq!(hotout.stdout, want, "on-demand hot entry");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sum_i64_requires_a_host_and_is_refused_by_hot_swap() {
    let ir = compile_source(SOURCE).unwrap();
    let compiled = compile(&ir).unwrap();
    for (outcome, output) in [
        run_with_output(&ir, "main", DEFAULT_STEPS),
        compiled.run_with_output("main", DEFAULT_FUEL),
    ] {
        assert!(
            matches!(&outcome, RunOutcome::Fault(s) if s.contains("no host")),
            "{}",
            outcome.render()
        );
        assert!(output.stdout.is_empty());
    }
    let refusal = refuse_host_ops(&ir).expect_err("hot swap must refuse host calls");
    assert!(refusal.contains(SUM_OP), "{refusal}");

    // Supplying the right table does not authorize an engine to compute the
    // sum itself: a failure from the selected operation must stop execution.
    struct RejectSum(HostTable);
    impl Host for RejectSum {
        fn retained_words(&self, _root: &mut dyn FnMut(u64)) {}
        fn table(&self) -> &HostTable {
            &self.0
        }
        fn call(&mut self, op: u32, _: Vec<HostVal>) -> Result<HostVal, String> {
            assert_eq!(self.0.ops[op as usize].name, SUM_OP);
            Err("sum unavailable".into())
        }
    }
    let mut host = RejectSum(ir.host.clone().unwrap());
    for (outcome, output) in [
        run_with_host(&ir, "main", DEFAULT_STEPS, &mut host),
        compiled.run_with_host("main", DEFAULT_FUEL, &mut host),
    ] {
        assert_eq!(
            outcome.render(),
            "panic: host operation `std::math::sum_i64` failed: sum unavailable"
        );
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn sum_i64_in_a_report_helper_is_refused_by_stateful_ui_entry() {
    let ir = compile_source(
        r#"use std::math;
struct State { total: i128 }
fn report_total() -> i128 effects(alloc) {
    let values: Vec<i64> = Vec::new();
    return math::sum_i64(&values);
}
fn render(state: &mut State, op: u64, key: u64, value: f32) -> () effects(alloc) {
    state.total = report_total();
}
"#,
    )
    .unwrap();
    let refusal = match ravum_lang_jit::hot::HotEngine::start(&ir, "render") {
        Ok(_) => panic!("a stateful UI entry accepted the sum host operation"),
        Err(err) => format!("{err:?}"),
    };
    assert!(refusal.contains(SUM_OP), "{refusal}");
    assert!(refusal.contains("INV-05"), "{refusal}");
}

#[test]
fn sum_i64_refuses_anything_but_a_borrowed_vec_of_i64() {
    for body in [
        "    let v: Vec<i32> = Vec::new();\n    let s = math::sum_i64(&v);",
        "    let v: Vec<i64> = Vec::new();\n    let s = math::sum_i64(v);",
        "    let s = math::sum_i64(3);",
    ] {
        let src = format!("use std::math;\nfn main() -> () effects(alloc) {{\n{body}\n}}\n");
        assert!(compile_source(&src).is_err(), "accepted: {body}");
    }
}
