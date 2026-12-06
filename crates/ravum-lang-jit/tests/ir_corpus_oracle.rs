//! T14 oracle: every single-file `run-pass` conformance program that the IR
//! lowers must print, in the interpreter **and** the JIT, the stdout the
//! conformance case expects (the output the rustc path is checked against),
//! and exit like it. A program the IR refuses is skipped here (it is counted
//! by `ir_refusal_census`), never reported as agreeing.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, run_with_output, StdHost, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

fn field(json: &str, key: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get(key)?.as_str().map(str::to_string)
}

#[test]
fn lowered_run_pass_programs_print_what_the_conformance_case_expects() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cases");
    let mut checked = 0;
    let mut host_checked = 0;
    let mut failures = Vec::new();
    let mut groups: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|g| g.unwrap().path())
        .collect();
    groups.sort();
    for group in groups {
        let mut cases: Vec<_> = std::fs::read_dir(&group)
            .unwrap()
            .map(|c| c.unwrap().path())
            .collect();
        cases.sort();
        for dir in cases {
            let Ok(cj) = std::fs::read_to_string(dir.join("case.json")) else {
                continue;
            };
            let v: serde_json::Value = serde_json::from_str(&cj).unwrap();
            if v["mode"] != "run-pass" || v.get("stdin").is_some() || v.get("args").is_some() {
                continue;
            }
            if std::fs::read_dir(dir.join("src"))
                .map(|d| d.count())
                .unwrap_or(0)
                != 1
            {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(dir.join("src/main.rv")) else {
                continue;
            };
            let Ok(ir) = compile_source(&src) else {
                continue;
            };
            let expected = field(&cj, "stdout_contains").unwrap_or_default();
            let name = dir.strip_prefix(&root).unwrap().display().to_string();
            if ir.host.is_some() {
                // UI-D30: host operations run on the interpreter and on the
                // JIT with the real standard host, each in a fresh
                // package-like directory (`.ravum/` exists, as in a
                // conformance run); both must agree byte for byte.
                let mut runs = Vec::new();
                for engine in 0..2 {
                    let work = std::env::temp_dir().join(format!(
                        "rv-corpus-host-{}-{}-{engine}",
                        std::process::id(),
                        host_checked
                    ));
                    let _ = std::fs::remove_dir_all(&work);
                    std::fs::create_dir_all(work.join(".ravum")).unwrap();
                    let back = std::env::current_dir().unwrap();
                    std::env::set_current_dir(&work).unwrap();
                    let mut host = StdHost::new(vec!["main".into()]);
                    let run = if engine == 0 {
                        Ok(run_with_host(&ir, "main", DEFAULT_STEPS, &mut host))
                    } else {
                        compile(&ir).map(|c| c.run_with_host("main", DEFAULT_FUEL, &mut host))
                    };
                    std::env::set_current_dir(back).unwrap();
                    let _ = std::fs::remove_dir_all(&work);
                    runs.push(run);
                }
                host_checked += 1;
                let native = runs.pop().unwrap();
                let (interp, iout) = runs.pop().unwrap().unwrap();
                match native {
                    Err(e) => failures.push(format!("{name}: JIT refused host operations: {e}")),
                    Ok((r, nout)) => {
                        if r.render() != interp.render() || nout != iout {
                            failures.push(format!(
                                "{name} (host): interpreter {} != JIT {}",
                                interp.render(),
                                r.render()
                            ));
                        }
                    }
                }
                if !iout.stdout.contains(&expected) {
                    failures.push(format!(
                        "{name} (host): stdout {:?} lacks {:?}",
                        iout.stdout, expected
                    ));
                } else if interp.render().contains("panic") || interp.render().contains("fault") {
                    failures.push(format!("{name} (host): stopped with {}", interp.render()));
                }
                continue;
            }
            let (interp, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
            let (native, nout) = match compile(&ir) {
                Ok(m) => m.run_with_output("main", DEFAULT_FUEL),
                Err(e) => {
                    failures.push(format!(
                        "{}: lowered but the JIT refused it: {e:?}",
                        dir.display()
                    ));
                    continue;
                }
            };
            checked += 1;
            if native.render() != interp.render() || nout != iout {
                failures.push(format!(
                    "{name}: interpreter {} != JIT {}",
                    interp.render(),
                    native.render()
                ));
            } else if !iout.stdout.contains(&expected) {
                failures.push(format!(
                    "{name}: stdout {:?} lacks {:?}",
                    iout.stdout, expected
                ));
            } else if interp.render().contains("panic") || interp.render().contains("fault") {
                failures.push(format!("{name}: stopped with {}", interp.render()));
            }
        }
    }
    eprintln!("corpus oracle: {checked} programs on interpreter + JIT, {host_checked} with the standard host on interpreter + JIT");
    assert!(checked >= 90, "only {checked} programs reached the oracle");
    assert!(
        failures.is_empty(),
        "{} of {checked}:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
