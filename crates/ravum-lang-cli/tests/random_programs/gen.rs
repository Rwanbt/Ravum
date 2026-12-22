//! Random `.rv` packages for the pruning oracle (see `random_programs.rs`).
//!
//! Inspired by rattle's `tests/random`: names come from very small pools, so
//! modules, imports, functions, structs, constants and variables compete for
//! them; the generator knows nothing of scopes, types or moves. Every
//! function and method logs a number of its own when it runs. Structural
//! lines (`{` ... `}`) carry their block, so blanking one blanks the whole
//! block and the braces stay balanced.

/// SplitMix64: deterministic from the seed, on every host.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x5241_5655_4d5f_5052)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    pub fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
}

/// Modules, functions, methods and variables share this pool.
const LOWER: &[&str] = &["a", "b", "p"];
/// Structs and constants share this one.
const UPPER: &[&str] = &["A", "B"];
const FIELDS: &[&str] = &["x", "y"];

#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    /// For a structural line: the first and last line of its block.
    pub block: Option<(usize, usize)>,
}

#[derive(Clone, Debug)]
pub struct File {
    /// Relative to the package root, e.g. `src/a.rv`.
    pub path: String,
    pub lines: Vec<Line>,
}

impl File {
    pub fn text(&self) -> String {
        let mut s = String::new();
        for l in &self.lines {
            s.push_str(&l.text);
            s.push('\n');
        }
        s
    }
}

pub struct Builder {
    lines: Vec<Line>,
    open: Vec<(usize, Vec<usize>)>,
    indent: usize,
}

impl Builder {
    fn new() -> Self {
        Builder {
            lines: Vec::new(),
            open: Vec::new(),
            indent: 0,
        }
    }
    fn pad(&self) -> String {
        "    ".repeat(self.indent)
    }
    fn line(&mut self, text: &str) {
        let t = format!("{}{}", self.pad(), text);
        self.lines.push(Line {
            text: t,
            block: None,
        });
    }
    fn open(&mut self, text: &str) {
        let at = self.lines.len();
        self.line(text);
        self.open.push((at, vec![at]));
        self.indent += 1;
    }
    /// `} else {`: part of the block opened last.
    fn middle(&mut self, text: &str) {
        self.indent -= 1;
        let at = self.lines.len();
        self.line(text);
        self.open.last_mut().unwrap().1.push(at);
        self.indent += 1;
    }
    fn close(&mut self, text: &str) {
        self.indent -= 1;
        let at = self.lines.len();
        self.line(text);
        let (start, mut members) = self.open.pop().unwrap();
        members.push(at);
        for m in members {
            self.lines[m].block = Some((start, at));
        }
    }
    fn finish(self) -> Vec<Line> {
        assert!(self.open.is_empty());
        self.lines
    }
}

pub struct Gen {
    rng: Rng,
    next_log: u32,
    max_lines: usize,
}

pub struct Package {
    pub files: Vec<File>,
}

impl Package {
    pub fn lines(&self) -> usize {
        self.files.iter().map(|f| f.lines.len()).sum()
    }
}

impl Gen {
    pub fn new(seed: u64, max_lines: usize) -> Self {
        Gen {
            rng: Rng::new(seed),
            next_log: 1,
            max_lines,
        }
    }

    pub fn package(mut self) -> Package {
        let mut files = Vec::new();
        let mut root = Builder::new();
        root.line("use std::io;");
        let mut mods: Vec<&str> = Vec::new();
        for _ in 0..self.rng.below(3) {
            let m = self.rng.pick(LOWER);
            mods.push(m);
            root.line(&format!("{}mod {m};", self.vis()));
        }
        self.items(&mut root, 1);
        self.main(&mut root);
        files.push(File {
            path: "src/main.rv".into(),
            lines: root.finish(),
        });
        mods.sort_unstable();
        mods.dedup();
        for m in mods {
            let mut b = Builder::new();
            if self.rng.chance(85) {
                b.line("use std::io;");
            }
            self.items(&mut b, 1);
            files.push(File {
                path: format!("src/{m}.rv"),
                lines: b.finish(),
            });
        }
        Package { files }
    }

    fn vis(&mut self) -> &'static str {
        if self.rng.chance(80) {
            "pub "
        } else {
            ""
        }
    }

    fn lower(&mut self) -> &'static str {
        self.rng.pick(LOWER)
    }

    fn upper(&mut self) -> &'static str {
        self.rng.pick(UPPER)
    }

    fn items(&mut self, b: &mut Builder, depth: usize) {
        let n = 2 + self.rng.below(4);
        for _ in 0..n {
            if b.lines.len() > self.max_lines {
                return;
            }
            match self.rng.below(9) {
                0 | 1 => self.use_line(b),
                2 => {
                    let v = self.vis();
                    let u = self.upper();
                    let e = if self.rng.chance(50) {
                        format!("{}", self.rng.below(10))
                    } else {
                        format!("{} + {}", self.upper(), self.rng.below(10))
                    };
                    b.line(&format!("{v}const {u}: i64 = {e};"));
                }
                3 => self.struct_item(b),
                4 => self.impl_item(b),
                5 if depth < 3 => {
                    let v = self.vis();
                    let m = self.lower();
                    b.open(&format!("{v}mod {m} {{"));
                    if self.rng.chance(70) {
                        b.line("use std::io;");
                    }
                    self.items(b, depth + 1);
                    b.close("}");
                }
                _ => self.fn_item(b, false),
            }
        }
    }

    fn path_prefix(&mut self) -> String {
        match self.rng.below(5) {
            0 => format!("crate::{}::", self.lower()),
            1 => "super::".into(),
            2 => format!("{}::", self.lower()),
            3 => format!("super::{}::", self.lower()),
            _ => "crate::".into(),
        }
    }

    fn use_line(&mut self, b: &mut Builder) {
        let v = if self.rng.chance(25) { "pub " } else { "" };
        let p = self.path_prefix();
        let last = if self.rng.chance(50) {
            self.lower()
        } else {
            self.upper()
        };
        b.line(&format!("{v}use {p}{last};"));
    }

    fn struct_item(&mut self, b: &mut Builder) {
        let v = self.vis();
        let u = self.upper();
        if self.rng.chance(30) {
            b.line(&format!("{v}struct {u} {{ x: i64, y: i64 }}"));
            return;
        }
        b.open(&format!("{v}struct {u} {{"));
        for f in FIELDS {
            if self.rng.chance(85) {
                let fv = self.vis();
                b.line(&format!("{fv}{f}: i64,"));
            }
        }
        b.close("}");
    }

    fn impl_item(&mut self, b: &mut Builder) {
        let u = self.upper();
        b.open(&format!("impl {u} {{"));
        for _ in 0..1 + self.rng.below(2) {
            let method = self.rng.chance(70);
            self.fn_item(b, method);
        }
        b.close("}");
    }

    fn fn_item(&mut self, b: &mut Builder, method: bool) {
        let v = self.vis();
        let f = self.lower();
        let recv = if method { "&self, " } else { "" };
        let effects = match self.rng.below(4) {
            0 => " effects(io, alloc)",
            1 => " effects(io)",
            _ => "",
        };
        // `n` is deliberately outside LOWER, so generated shadowing and writes
        // cannot break the decreasing-recursion argument used by `call`.
        b.open(&format!("{v}fn {f}({recv}n: i64) -> i64{effects} {{"));
        self.body(b, method);
        let e = if self.rng.chance(50) {
            "n".to_string()
        } else {
            self.expr(method, 2)
        };
        match self.rng.below(3) {
            0 => b.line(&e),
            1 => b.line(&format!("return {e};")),
            _ => {
                // A refused `return` keeps a fallback, so the function survives.
                b.open("if n < 100 {");
                b.line(&format!("return {e};"));
                b.close("}");
                b.line("return 0;");
            }
        }
        b.close("}");
    }

    fn main(&mut self, b: &mut Builder) {
        b.open("fn main() {");
        b.line("let n: i64 = 3;");
        self.body(b, false);
        // Every name the pools allow, so whatever survives can be reached.
        for f in LOWER {
            b.line(&format!("io::println(&{f}(n).to_string());"));
            for m in LOWER {
                b.line(&format!("io::println(&{m}::{f}(n).to_string());"));
            }
        }
        for u in UPPER {
            for f in LOWER {
                b.line(&format!("io::println(&{u}::{f}(n).to_string());"));
                b.line(&format!(
                    "io::println(&{u} {{ x: 1, y: 2 }}.{f}(n).to_string());"
                ));
            }
        }
        for _ in 0..2 + self.rng.below(6) {
            let c = if self.rng.chance(30) {
                format!("{}(n)", self.lower())
            } else if self.rng.chance(50) {
                let (m, f) = (self.lower(), self.lower());
                match self.rng.below(3) {
                    0 => format!("{m}::{f}(n)"),
                    1 => format!("crate::{m}::{f}(n)"),
                    _ => format!("{m}::{}::{f}(n)", self.lower()),
                }
            } else {
                self.call(false)
            };
            b.line(&format!("io::println(&{c}.to_string());"));
        }
        b.close("}");
    }

    fn log(&mut self, b: &mut Builder) {
        let id = self.next_log;
        self.next_log += 1;
        b.line(&format!("io::println(\"{id}\");"));
    }

    fn body(&mut self, b: &mut Builder, method: bool) {
        self.log(b);
        for _ in 0..1 + self.rng.below(5) {
            match self.rng.below(8) {
                0 => {
                    let l = self.lower();
                    let e = self.expr(method, 2);
                    b.line(&format!("let {l}: i64 = {e};"));
                }
                1 => {
                    let l = self.lower();
                    let e = self.expr(method, 2);
                    b.line(&format!("let mut {l} = {e};"));
                }
                2 => {
                    let l = self.lower();
                    let u = self.upper();
                    let (x, y) = (self.expr(method, 1), self.expr(method, 1));
                    b.line(&format!("let {l} = {u} {{ x: {x}, y: {y} }};"));
                }
                3 => {
                    let l = self.lower();
                    let e = self.expr(method, 2);
                    b.line(&format!("{l} = {e};"));
                }
                4 => {
                    let e = self.expr(method, 2);
                    b.line(&format!("io::println(&({e}).to_string());"));
                }
                5 => {
                    b.open("if n > 0 {");
                    for _ in 0..1 + self.rng.below(2) {
                        let c = self.call(method);
                        if self.rng.chance(50) {
                            let l = self.lower();
                            b.line(&format!("let {l} = {c};"));
                        } else {
                            b.line(&format!("io::println(&{c}.to_string());"));
                        }
                    }
                    b.close("}");
                }
                6 => {
                    let l = self.lower();
                    b.line(&format!("let mut {l}: i64 = 0;"));
                    b.open(&format!("while {l} < 3 {{"));
                    b.line(&format!("{l} = {l} + 1;"));
                    b.line(&format!("io::println(&{l}.to_string());"));
                    b.close("}");
                }
                _ => {
                    let (x, y) = (self.expr(method, 1), self.expr(method, 1));
                    b.open(&format!("if {x} > {y} {{"));
                    let e = self.expr(method, 1);
                    b.line(&format!("io::println(&({e}).to_string());"));
                    b.middle("} else {");
                    let l = self.lower();
                    let e = self.expr(method, 1);
                    b.line(&format!("{l} = {e};"));
                    b.close("}");
                }
            }
        }
    }

    /// A call that always shrinks `n` (only generated under `if n > 0`, or
    /// from `main`), so that every run terminates.
    fn call(&mut self, method: bool) -> String {
        let f = self.lower();
        match self.rng.below(if method { 9 } else { 8 }) {
            0..=2 => format!("{f}(n - 1)"),
            3 => format!("{}::{f}(n - 1)", self.lower()),
            4 => format!("{}{f}(n - 1)", self.path_prefix()),
            5 => format!("{}::{f}(n - 1)", self.upper()),
            6 => format!("{}.{f}(n - 1)", self.lower()),
            7 => {
                let u = self.upper();
                format!("{u} {{ x: 1, y: 2 }}.{f}(n - 1)")
            }
            _ => format!("self.{f}(n - 1)"),
        }
    }

    fn expr(&mut self, method: bool, depth: usize) -> String {
        if depth > 0 && self.rng.chance(40) {
            let a = self.expr(method, depth - 1);
            let c = self.expr(method, depth - 1);
            let op = if self.rng.chance(50) { "+" } else { "-" };
            return format!("{a} {op} {c}");
        }
        match self.rng.below(if method { 9 } else { 8 }) {
            0 | 1 => format!("{}", self.rng.below(10)),
            2 => "n".to_string(),
            3 | 4 => self.lower().to_string(),
            5 => self.upper().to_string(),
            6 => format!("{}.{}", self.lower(), self.rng.pick(FIELDS)),
            7 => format!("{}::{}", self.lower(), self.upper()),
            _ => format!("self.{}", self.rng.pick(FIELDS)),
        }
    }
}
