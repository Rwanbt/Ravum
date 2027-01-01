//! Memory of 256 fibers, each waiting for the next (DEC-1221): `thread_memory interp|jit [threads]`.
//! Linux only (reads `/proc/self/status`); a measure, not a test.

use ravum_lang_ir::interp::{run_with_host_seeded, StdHost, DEFAULT_STEPS};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: u32 = args.get(2).map_or(255, |s| s.parse().unwrap());
    let source = format!(
        "use std::thread;\n\
         fn make(n: i64) -> i64 effects(thread, alloc) {{\n    if n == 0 {{ return 0; }}\n    \
         let h: JoinHandle<i64> = thread::spawn(make, n - 1);\n    \
         return thread::join(h) + 1;\n}}\n\
         fn main() -> () effects(thread, alloc) {{\n    drop(make({n}));\n}}\n"
    );
    let ir = ravum_lang_ir::compile_source(&source).unwrap();
    let mut host = StdHost::new(vec!["memory".into()]);
    let jit = ravum_lang_jit::compile(&ir).unwrap();
    let started = std::time::Instant::now();
    let r = match args.get(1).map(String::as_str) {
        Some("interp") => run_with_host_seeded(&ir, "main", DEFAULT_STEPS, &mut host, 0).0,
        _ => {
            jit.run_with_host_seeded("main", DEFAULT_STEPS, &mut host, 0)
                .0
        }
    };
    let elapsed = started.elapsed();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let peak: Vec<&str> = status
        .lines()
        .filter(|l| l.starts_with("VmHWM") || l.starts_with("VmPeak"))
        .collect();
    println!("{} {elapsed:?} {peak:?}", r.render());
}
