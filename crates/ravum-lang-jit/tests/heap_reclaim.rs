//! IR run-heap reclamation (RFC-IR-HEAP-RECLAIM): programs that allocate far
//! more than the heap limit finish, and the values they keep stay intact.

mod reclaim;

use ravum_lang_ir::compile_source;
use ravum_lang_jit::hot::HotEngine;

#[test]
fn programs_beyond_the_heap_limit_finish_and_keep_their_values() {
    reclaim::check_all();
}

/// A swap recompiles only the changed functions: the unchanged caller, which
/// holds the handles, must still be read by the collector.
#[test]
fn an_unchanged_caller_keeps_its_values_across_a_swap() {
    let v1 = r#"use std::io;
fn big() -> String effects(alloc) {
    let mut s: String = String::from("x");
    for i in 0..16 {
        let c: String = s.clone();
        s.push_str(c.as_str());
    }
    return s;
}
fn label() -> String effects(alloc) { return String::from("v1"); }
fn main() -> () effects(io, alloc) {
    let kept: String = label();
    let b: String = big();
    for i in 0..8192 {
        let c: String = b.clone();
    }
    io::println(kept.as_str());
}
"#;
    let (mut engine, mut rt) = HotEngine::start(&compile_source(v1).unwrap(), "main").unwrap();
    let (r, out) = rt.run_nullary_with_output(engine.messages());
    assert_eq!(
        (r.render().as_str(), out.stdout.as_str()),
        ("value () ()", "v1\n")
    );
    let v2 = v1.replace("\"v1\"", "\"v2\"");
    let report = engine.update(&compile_source(&v2).unwrap()).unwrap();
    assert_eq!(report.recompiled, ["label"]);
    assert!(rt.poll());
    let (r, out) = rt.run_nullary_with_output(engine.messages());
    assert_eq!(
        (r.render().as_str(), out.stdout.as_str()),
        ("value () ()", "v2\n")
    );
}
