//! G4.1 probe: JIT hot swap, JIT migration and interpreter support per host
//! state type. Copy to `crates/ravum-lang-jit/tests/`, then run with
//! `G41_DIR=$G41_WORK/jit cargo test --release -p ravum-lang-jit --test jit_interp_probe -- --nocapture`.
use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_dsp, DEFAULT_STEPS};
use ravum_lang_jit::hot::HotEngine;

#[test]
fn matrix() {
    let dir = std::env::var("G41_DIR").expect("G41_DIR");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            e.unwrap().file_name().to_str()?.strip_suffix(".dsp.v1.rv").map(String::from)
        })
        .collect();
    names.sort();
    for n in names {
        let src = |shape: &str, v: &str| {
            std::fs::read_to_string(format!("{dir}/{n}.{shape}.{v}.rv")).unwrap()
        };
        let ir = match compile_source(&src("dsp", "v1")) {
            Ok(ir) => ir,
            Err(e) => {
                println!("{n}: IR refused: {}", format!("{e:?}").chars().take(200).collect::<String>());
                continue;
            }
        };
        let interp = match run_dsp(&ir, Some("init"), "process_sample", &[0.0, 0.0], DEFAULT_STEPS) {
            Ok(v) => format!("ok {v:?}"),
            Err(e) => format!("{e:?}"),
        };
        let jit = match HotEngine::start(&ir, "process_sample") {
            Err(e) => format!("refused: {e}"),
            Ok((mut engine, mut rt)) => {
                let a = rt.process_sample(0.0);
                let b = rt.process_sample(0.0);
                match engine.update(&compile_source(&src("dsp", "v2")).unwrap()) {
                    Ok(_) => {
                        rt.poll();
                        format!("ok {a} {b} swap {} words {:?}", rt.process_sample(0.0), &rt.state_words()[..rt.state_words().len().min(6)])
                    }
                    Err(e) => format!("update refused: {e}"),
                }
            }
        };
        let ui = match compile_source(&src("ui", "v1")) {
            Err(e) => format!("IR refused: {e:?}"),
            Ok(ir) => match HotEngine::start(&ir, "run") {
                Err(e) => format!("refused: {e}"),
                Ok((mut engine, mut rt)) => {
                    let m = engine.messages().to_vec();
                    let (o, _) = rt.run_host_with_output(0, 0, 0.0, &m);
                    match engine.update(&compile_source(&src("ui", "v2")).unwrap()) {
                        Ok(_) => {
                            rt.poll();
                            let (p, _) = rt.run_host_with_output(0, 0, 0.0, &m);
                            format!("ok {o:?}/{p:?} words {:?}", &rt.state_words()[..rt.state_words().len().min(6)])
                        }
                        Err(e) => format!("update refused: {e}"),
                    }
                }
            },
        };
        let migrate = match HotEngine::start(&ir, "process_sample") {
            Err(_) => "n/a".to_string(),
            Ok((mut engine, mut rt)) => {
                rt.process_sample(0.0);
                let before = rt.state_words().to_vec();
                match engine.update(&compile_source(&src("dsp", "v3")).unwrap()) {
                    Err(e) => format!("update refused: {e}"),
                    Ok(r) => {
                        rt.poll_event();
                        match engine.collect_migration() {
                            Err(e) => format!("refused: {e}"),
                            Ok(()) => {
                                let adopted = rt.poll();
                                let out = rt.process_sample(0.0);
                                format!(
                                    "pending {} adopted {adopted} next {out} words {}->{}",
                                    r.migration_pending,
                                    before.len(),
                                    rt.state_words().len()
                                )
                            }
                        }
                    }
                }
            }
        };
        println!("{n}: interp[{interp}] jit-dsp[{jit}] ui[{ui}] jit-migrate[{migrate}]");
    }
}

#[test]
fn interpreter_reads_heap_state_across_calls() {
    let src = "struct State { v: String }\nfn init() -> State effects(alloc) { State { v: String::from(\"abc\") } }\nfn process_sample(state: &mut State, input: f32) -> f32 effects() { state.v.len() as f32 }\n";
    let ir = compile_source(src).unwrap();
    println!("heap state read back: {:?}", run_dsp(&ir, Some("init"), "process_sample", &[0.0; 3], DEFAULT_STEPS));
}
