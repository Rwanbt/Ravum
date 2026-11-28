//! IR v1.11: `String::replace` / `str::replace` (STD-9.8). Interpreter and
//! JIT agree on overlapping, empty and Unicode patterns; malformed IR and
//! real-time use are refused fail-closed.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run, run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
fn show(s: &String) -> () effects(io) { io::println(s.as_str()); }
fn main() -> () effects(io, alloc) {
    let s = String::from("aaa");
    show(&s.replace("aa", "b"));
    show(&s.replace("", "-"));
    show(&String::from("").replace("", "x"));
    show(&String::from("aé😀b").replace("😀", "<>"));
    show(&String::from("abab").replace("ab", "x"));
    show(&String::from("abc").replace("z", "q"));
    let text: &str = "str-str";
    show(&text.replace("str", "s"));
    show(&"é".replace("", "😀"));
}
"#;

const EXPECTED: &str = "ba\n-a-a-a-\nx\naé<>b\nxx\nabc\ns-s\n😀é😀\n";

#[test]
fn replace_agrees_with_the_interpreter() {
    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    assert_eq!(native.render(), "value () ()");
    assert_eq!(nout.stdout, EXPECTED);
}

#[test]
fn malformed_replace_and_real_time_use_are_refused() {
    use ravum_lang_ir::ir::{Inst, Ty};
    let mut ir = compile_source(SOURCE).unwrap();
    ir.validate().unwrap();
    let (function, block, index) = ir
        .functions
        .iter()
        .enumerate()
        .find_map(|(fi, f)| {
            f.blocks.iter().enumerate().find_map(|(bi, b)| {
                b.insts
                    .iter()
                    .position(|i| matches!(i, Inst::StrReplace { .. }))
                    .map(|i| (fi, bi, i))
            })
        })
        .expect("replace lowering emits the new instruction");
    let wide = ir.functions[function].locals.len() as u32;
    ir.functions[function].locals.push(Ty::I64);
    let Inst::StrReplace { h, from, to, .. } = &ir.functions[function].blocks[block].insts[index]
    else {
        unreachable!()
    };
    ir.functions[function].blocks[block].insts[index] = Inst::StrReplace {
        dst: wide,
        h: *h,
        from: *from,
        to: *to,
    };
    assert!(ir.validate().is_err(), "non-object destination accepted");
    assert!(ravum_lang_ir::Module::from_json(&ir.to_json()).is_err());
    assert!(run(&ir, "main", DEFAULT_STEPS)
        .render()
        .contains("invalid IR"));
    assert!(compile(&ir).is_err());

    let valid = compile_source(
        "fn process_sample(x: f32) -> f32 effects(alloc) { let _s = String::from(\"a\").replace(\"a\", \"b\"); return x; }\n",
    )
    .unwrap();
    match ravum_lang_jit::hot::HotEngine::start(&valid, "process_sample") {
        Err(ravum_lang_jit::hot::Refusal::Invalid(detail)) => {
            assert!(detail.contains("INV-05"), "{detail}");
        }
        _ => panic!("replace must be refused in a real-time module"),
    }
}
