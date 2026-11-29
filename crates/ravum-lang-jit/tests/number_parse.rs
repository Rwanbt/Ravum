//! STD-7 parsing in both execution engines, including `Error.message`.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run, run_with_output, DEFAULT_STEPS};
use ravum_lang_ir::ir::{Inst, Ty};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
use std::string;
use std::string::parse_f64;
fn show_int(r: Result<i64, Error>) -> () effects(io, alloc) {
    match r {
        Ok(n) => io::println(&n.to_string()),
        Err(e) => io::println(&e.message),
    }
}
fn show_float(r: Result<f64, Error>) -> () effects(io, alloc) {
    match r {
        Ok(n) => io::println(&n.to_string()),
        Err(e) => io::println(&e.message),
    }
}
fn main() -> () effects(io, alloc) {
    let n = String::from("-9223372036854775808");
    show_int(string::parse_i64(&n));
    show_int(n.parse_i64());
    show_int("9223372036854775808".parse_i64());
    show_int(string::parse_i64(" -1"));
    show_float(parse_f64("1.25e2"));
    show_float(".5".parse_f64());
    show_float(String::from("1e309").parse_f64());
    show_float(String::from("-1e-400").parse_f64());
    show_float(parse_f64("+InFiNiTy"));
}
"#;

#[test]
fn strict_parse_results_and_messages_agree() {
    let ir = compile_source(SOURCE).unwrap();
    let ir = ravum_lang_ir::Module::from_json(&ir.to_json()).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(interpreted.render(), "value () ()");
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(iout, nout);
    assert_eq!(
        nout.stdout,
        concat!(
            "-9223372036854775808\n-9223372036854775808\n",
            "number too large to fit in target type\ninvalid digit found in string\n125\n",
            "invalid float literal\nfloat overflow\n-0\ninf\n",
        )
    );
}

#[test]
fn malformed_parse_is_rejected_by_both_engines() {
    let mut ir = compile_source(SOURCE).unwrap();
    let parse = ir
        .functions
        .iter_mut()
        .flat_map(|f| &mut f.blocks)
        .flat_map(|b| &mut b.insts)
        .find(|i| matches!(i, Inst::StrParse { .. }))
        .unwrap();
    let Inst::StrParse { ty, .. } = parse else {
        unreachable!()
    };
    *ty = Ty::U64;
    assert!(ir.validate().unwrap_err().contains("mistyped string parse"));
    assert!(ravum_lang_ir::Module::from_json(&ir.to_json()).is_err());
    assert!(run(&ir, "main", DEFAULT_STEPS)
        .render()
        .contains("invalid IR"));
    assert!(compile(&ir).is_err());
}

#[test]
fn real_time_rejects_number_parsing() {
    let ir = compile_source(
        r#"fn process_sample(x: f32) -> f32 effects(alloc) {
            let _result = "1.0".parse_f64();
            return x;
        }"#,
    )
    .unwrap();
    // The literal is itself a heap instruction. Check the parse classifier
    // directly so that a refusal caused only by the literal isn't enough.
    let parse = ir
        .functions
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .find(|i| matches!(i, Inst::StrParse { .. }))
        .unwrap();
    assert!(parse.touches_heap_or_io());
    match ravum_lang_jit::hot::HotEngine::start(&ir, "process_sample") {
        Err(ravum_lang_jit::hot::Refusal::Invalid(detail)) => {
            assert!(detail.contains("INV-05"), "{detail}");
        }
        _ => panic!("number parsing must be refused in a real-time module"),
    }
}
