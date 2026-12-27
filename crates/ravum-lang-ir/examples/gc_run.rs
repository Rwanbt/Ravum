//! Run `main` of a single-file program in the interpreter, for heap
//! measurements (`RAVUM_GC_LOG=1`, see `benchmarks/gc`).

use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: gc_run <file.rv>");
        return ExitCode::from(2);
    };
    let src = match std::fs::read_to_string(&path) {
        Ok(src) => src,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let module = match ravum_lang_ir::compile_source(&src) {
        Ok(module) => module,
        Err(e) => {
            eprintln!("{path}: {e:?}");
            return ExitCode::FAILURE;
        }
    };
    let (outcome, output) = ravum_lang_ir::interp::run_with_output(&module, "main", u64::MAX);
    print!("{}", output.stdout);
    println!("outcome: {}", outcome.render());
    ExitCode::SUCCESS
}
