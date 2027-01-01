//! IR v1.17 / STD-8.1 (UI-D29): `assert` is lowered to a located trap, so the
//! interpreter and the JIT print the same Ravum `file:line:col` text, and a
//! passing assertion changes nothing.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

fn both(src: &str) -> (String, String) {
    let ir = compile_source(src).expect("lowered");
    let (interpreted, _) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, _) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(
        native.render(),
        interpreted.render(),
        "engines disagree for {src}"
    );
    (interpreted.render(), src.to_string())
}

#[test]
fn a_failing_assert_stops_with_the_spec_text_on_both_engines() {
    let src = "fn main() effects(panic) {\n    assert(1 == 2);\n}\n";
    let (outcome, _) = both(src);
    // `compile_source` names its single input `src/lib.rv`; the coordinates
    // are the call's own (`assert` starts at column 5 of line 2).
    assert!(
        outcome.contains("panic: assertion failed: src/lib.rv:2:5"),
        "{outcome}"
    );
}

#[test]
fn a_passing_assert_runs_to_completion() {
    let src = "use std::io;\nfn main() effects(io, panic) {\n    assert(1 == 1);\n    io::println(\"ok\");\n}\n";
    let ir = compile_source(src).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(iout, nout);
    assert!(iout.stdout.contains("ok"), "{:?}", iout.stdout);
}

#[test]
fn assert_is_refused_under_the_real_time_profile() {
    // `assert` carries the `panic` effect, so a real-time entry cannot use it
    // (INV-05 stays intact: no UI, no allocation, but a stop is allowed
    // only where the profile allows panics).
    let src = "fn gain(x: f32) -> f32 effects(rt) {\n    assert(x > 0.0);\n    return x;\n}\n";
    let err = compile_source(src).unwrap_err();
    let text = format!("{err:?}");
    assert!(text.contains("EFF") || text.contains("panic"), "{text}");
}
