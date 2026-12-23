//! Generative oracle for `task::timeout`, cancellation and the virtual clock
//! (ANET-5): publication (`run --profile det`) vs IR interpreter vs JIT.
//! Nothing depends on real time: under `det` the clock only counts executor
//! rounds.
//!
//! Generated: a call tree of `async fn`s with `yield_now`, `.await`, nested
//! deadlines (0 ms, a few ms around the number of yields, never reached),
//! futures that never end, tasks spawned by cancelled and completed futures,
//! nested `block_on`, `i64`, `String` and `()` results, owned `Vec`/`String`
//! locals live across a cancellation, early `return`, and injected traps.
//! Not generated: timeouts on sockets (see `random_net`), threads or channels
//! (see `random_concurrency`), deadlines over a few dozen ms.
//!
//! Long campaign: `RAVUM_TIMEOUT_SEED=0 RAVUM_TIMEOUT_COUNT=500
//! cargo test --release -p ravum-lang-cli --test random_timeout -- --ignored --nocapture`

mod random_engines;

use std::collections::BTreeMap;
use std::fmt::Write;

use random_engines::{campaign_range, differs, in_process, Package, Rng};
use ravum_lang_ir::compile_source;

const EFFECTS: &str = "effects(io, alloc, async, nondet, panic)";
const RETURNS: [&str; 3] = ["i64", "String", "()"];

struct Program {
    rng: Rng,
    /// Return type of each `f{i}`; `f{i}` only calls a higher index.
    funcs: Vec<usize>,
}

impl Program {
    fn deadline(&mut self) -> u64 {
        match self.rng.below(8) {
            0 => 0,
            1 => 600_000_000,
            2 => 7 + self.rng.below(30),
            _ => 1 + self.rng.below(6),
        }
    }

    /// Statements of a body; `n` is its running `i64`.
    fn block(&mut self, me: usize, depth: u32, out: &mut String) {
        let stmts = 1 + self.rng.below(4);
        for s in 0..stmts {
            let tag = me as u64 * 100 + u64::from(depth) * 10 + s;
            let callee = (me + 1 < self.funcs.len())
                .then(|| me + 1 + self.rng.below((self.funcs.len() - me - 1) as u64) as usize);
            match (self.rng.below(12), callee) {
                (0, _) => out.push_str("task::yield_now().await;\n"),
                (1, _) => {
                    let times = self.rng.below(8);
                    writeln!(
                        out,
                        "for i{tag} in 0..{times} {{ n = n + 1; task::yield_now().await; }}"
                    )
                    .unwrap();
                }
                (2, _) if depth < 2 => {
                    let times = 1 + self.rng.below(4);
                    writeln!(out, "for k{tag}_{depth} in 0..{times} {{").unwrap();
                    self.block(me, depth + 1, out);
                    out.push_str("}\n");
                }
                (3, _) => {
                    writeln!(out, "io::println((n * 1000 + {tag}).to_string().as_str());").unwrap()
                }
                (4..=6, Some(c)) => {
                    let ms = self.deadline();
                    let x = self.rng.below(50);
                    match self.funcs[c] {
                        0 => writeln!(out, "match task::timeout({ms}u64, f{c}({x})).await {{ Some(v) => {{ n = n + v % 1000; io::println(v.to_string().as_str()); }} None => {{ io::println(\"late {tag}\"); }} }}").unwrap(),
                        1 => writeln!(out, "match task::timeout({ms}u64, f{c}({x})).await {{ Some(v) => {{ io::println(v.as_str()); }} None => {{ io::println(\"late {tag}\"); }} }}").unwrap(),
                        _ => writeln!(out, "if task::timeout({ms}u64, f{c}({x})).await.is_none() {{ io::println(\"late {tag}\"); }}").unwrap(),
                    }
                }
                (7, Some(c)) => {
                    let x = self.rng.below(50);
                    match self.funcs[c] {
                        0 => writeln!(out, "n = n + f{c}({x}).await % 1000;").unwrap(),
                        1 => writeln!(
                            out,
                            "let t{tag}: String = f{c}({x}).await;\nio::println(t{tag}.as_str());"
                        )
                        .unwrap(),
                        _ => writeln!(out, "f{c}({x}).await;").unwrap(),
                    }
                }
                (8, Some(c)) => {
                    let x = self.rng.below(50);
                    if self.funcs[c] == 2 {
                        writeln!(out, "task::spawn(f{c}({x}));").unwrap();
                    } else {
                        writeln!(out, "task::spawn(beat({tag}, {x} % 9));").unwrap();
                    }
                }
                (9, _) => {
                    let ms = self.deadline().min(40);
                    writeln!(out, "if task::timeout({ms}u64, forever({tag})).await.is_none() {{ io::println(\"cut {tag}\"); }}").unwrap();
                }
                (10, Some(c)) if self.funcs[c] == 0 => {
                    let x = self.rng.below(50);
                    writeln!(out, "n = n + task::block_on(f{c}({x})) % 1000;").unwrap();
                }
                (11, _) => {
                    let at = self.rng.below(40);
                    if self.rng.chance(8) {
                        writeln!(out, "if n == {at} {{ let z: i64 = 0; n = n / z; }}").unwrap();
                    } else {
                        writeln!(out, "kept.push(n); held.push_str(\"+\");").unwrap();
                    }
                }
                _ => writeln!(out, "n = (n * 3 + {tag}) % 1009;").unwrap(),
            }
        }
    }
}

fn program(seed: u64) -> String {
    let mut p = Program {
        rng: Rng(seed),
        funcs: Vec::new(),
    };
    let count = 2 + p.rng.below(4);
    for _ in 0..count {
        let ret = p.rng.below(3) as usize;
        p.funcs.push(ret);
    }
    let mut src = format!(
        "use std::io;\nuse std::task;\n\n\
         async fn beat(tag: i64, times: i64) -> () {EFFECTS} {{\n    \
         for i in 0..times {{ io::println((tag * 100 + i as i64).to_string().as_str()); task::yield_now().await; }}\n}}\n\n\
         async fn forever(tag: i64) -> () {EFFECTS} {{\n    \
         let mut turns: i64 = 0;\n    let note: String = tag.to_string();\n    \
         loop {{ task::yield_now().await; turns = turns + 1; if turns < 4 {{ io::println(note.as_str()); }} }}\n}}\n\n"
    );
    for i in 0..p.funcs.len() {
        let ret = p.funcs[i];
        let mut body = String::new();
        p.block(i, 0, &mut body);
        let early = if p.rng.chance(4) {
            let value = ["n + 1", "String::from(\"early\")", "()"][ret];
            let value = if ret == 2 {
                String::from("return;")
            } else {
                format!("return {value};")
            };
            format!("if n % 3 == 0 {{ task::yield_now().await; {value} }}\n")
        } else {
            String::new()
        };
        let tail = [
            "return n + kept.len() as i64;",
            "held.push_str(n.to_string().as_str());\n    return held;",
            "io::println(held.as_str());",
        ][ret];
        writeln!(
            src,
            "async fn f{i}(x: i64) -> {} {EFFECTS} {{\n    let mut n: i64 = x;\n    \
             let mut kept: Vec<i64> = Vec::new();\n    let mut held: String = String::from(\"h{i}\");\n\
             {body}{early}    {tail}\n}}\n",
            RETURNS[ret]
        )
        .unwrap();
    }
    let mut run = String::new();
    for i in 0..p.funcs.len() {
        if i == 0 || p.rng.chance(2) {
            let ms = p.deadline();
            writeln!(run, "    if task::timeout({ms}u64, f{i}({i})).await.is_none() {{ io::println(\"top {i}\"); }}").unwrap();
        }
    }
    let drain = p.rng.below(12);
    format!(
        "{src}async fn run() -> () {EFFECTS} {{\n{run}    for i in 0..{drain} {{ task::yield_now().await; }}\n    io::println(\"end\");\n}}\n\n\
         fn main() -> () {EFFECTS} {{\n    task::block_on(run());\n    io::println(\"done\");\n}}\n"
    )
}

fn campaign(first: u64, count: u64) {
    let package = Package::new(&format!("timeout-{first}"));
    let mut exits: BTreeMap<i32, u32> = BTreeMap::new();
    let (mut late, mut cut) = (0usize, 0usize);
    let mut refused = Vec::new();
    let mut divergences = Vec::new();
    for seed in first..first + count {
        let src = program(seed);
        let publication = package.publication(
            &src,
            &["--profile", "det", "--seed", &(seed % 7).to_string()],
        );
        assert!(
            publication.2.contains("profile det: seed="),
            "seed {seed}: the generator wrote a program that does not run:\n{}\n{src}",
            publication.2
        );
        *exits.entry(publication.0).or_default() += 1;
        late += publication.1.matches("late ").count() + publication.1.matches("top ").count();
        cut += publication.1.matches("cut ").count();
        let ir = match compile_source(&src) {
            Ok(ir) => ir,
            Err(e) => {
                refused.push(format!("seed {seed}: {e:?}\n{src}"));
                continue;
            }
        };
        for (name, outcome, output) in in_process(&ir, seed % 7) {
            if let Some(d) = differs(name, &outcome, &output.stdout, &publication) {
                divergences.push(format!("seed {seed} {d}\n{src}"));
            }
        }
    }
    eprintln!(
        "random timeout: seeds {first}..{}, publication exit codes {exits:?}, {late} expired call(s), \
         {cut} cancelled endless future(s), {} refused by the IR, {} divergence(s)",
        first + count,
        refused.len(),
        divergences.len()
    );
    assert!(
        refused.is_empty(),
        "{} refused, first:\n{}",
        refused.len(),
        refused[0]
    );
    assert!(
        divergences.is_empty(),
        "{} divergence(s), first:\n{}",
        divergences.len(),
        divergences[0]
    );
}

/// Found by the campaign (seed 438): the publication forgot what the round
/// around a nested `block_on` waited for, so this deadline only expired once
/// `busy` had ended, and never with an endless one.
#[test]
fn a_nested_block_on_does_not_stop_the_virtual_clock() {
    let src = r#"use std::io;
use std::task;

async fn nothing() -> () effects(async) {}

async fn busy() -> () effects(io, alloc, async) {
    for i in 0..40 {
        task::block_on(nothing());
        task::yield_now().await;
    }
    io::println("busy done");
}

async fn forever() -> () effects(async) {
    loop { task::yield_now().await; }
}

async fn run() -> () effects(io, alloc, async, nondet) {
    task::spawn(busy());
    if task::timeout(3u64, forever()).await.is_none() { io::println("expired"); }
}

fn main() -> () effects(io, alloc, async, nondet) {
    task::block_on(run());
}
"#;
    let package = Package::new("timeout-nested");
    let publication = package.publication(src, &["--profile", "det"]);
    assert_eq!(publication.1, "expired\nbusy done\n", "{}", publication.2);
    for (name, outcome, output) in in_process(&compile_source(src).unwrap(), 0) {
        assert_eq!(differs(name, &outcome, &output.stdout, &publication), None);
    }
}

#[test]
fn random_timeout_smoke() {
    campaign(0, 6);
}

#[test]
#[ignore = "long campaign; run explicitly"]
fn random_timeout_campaign() {
    let (first, count) = campaign_range("RAVUM_TIMEOUT", 500);
    campaign(first, count);
}
