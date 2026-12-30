//! STD-10.9..10.12: `Vec::sort`, `insert`, `remove` and `contains` give the
//! same output and the same panic in the interpreter and in native code. The
//! expected text is the one of the `rustc` path (conformance `run/vec-ops`).

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;

struct Item { id: i64, name: String }
struct Bag { items: Vec<String> }

fn show(v: &Vec<i64>) {
    let mut i: usize = 0;
    while i < v.len() {
        io::println(v[i].to_string().as_str());
        i += 1;
    }
}

fn shows(v: &Vec<String>) {
    let mut i: usize = 0;
    while i < v.len() {
        io::println(v[i].as_str());
        i += 1;
    }
}

fn main() {
    let mut v: Vec<i64> = Vec::new();
    v.push(3);
    v.push(-1);
    v.push(2);
    let end = v.len();
    v.insert(end, 9);
    v.insert(0, 5);
    v.sort();
    show(&v);
    let last = v.len() - 1;
    let r = v.remove(last);
    io::println(r.to_string().as_str());
    let two: i64 = 2;
    let no: i64 = 42;
    io::println(v.contains(&two).to_string().as_str());
    io::println(v.contains(&no).to_string().as_str());

    let z: f64 = 0.0;
    let mut f: Vec<f64> = Vec::new();
    f.push(z / z);
    f.push(1.0);
    f.push(-z);
    f.push(z);
    f.push(-1.0);
    f.sort();
    let mut i: usize = 0;
    while i < f.len() {
        io::println(f[i].to_string().as_str());
        i += 1;
    }
    let n = z / z;
    io::println(f.contains(&n).to_string().as_str());
    io::println(f.contains(&z).to_string().as_str());

    let mut w: Vec<i128> = Vec::new();
    w.push(5);
    w.push(-7);
    w.insert(1, 100);
    w.sort();
    let m: i128 = -7;
    io::println(w.contains(&m).to_string().as_str());
    let x = w.remove(0);
    io::println(x.to_string().as_str());

    let mut s: Vec<u8> = Vec::new();
    s.push(200);
    s.push(3);
    s.sort();
    io::println(s[0].to_string().as_str());
    let mut c: Vec<char> = Vec::new();
    c.push('b');
    c.push('a');
    c.sort();
    io::println(c[0].to_string().as_str());

    let mut bag = Bag { items: Vec::new() };
    bag.items.push(String::from("b"));
    bag.items.insert(0, String::from("a"));
    let key = String::from("b");
    io::println(bag.items.contains(&key).to_string().as_str());
    let taken = bag.items.remove(0);
    io::println(taken.as_str());
    shows(&bag.items);

    let mut items: Vec<Item> = Vec::new();
    items.push(Item { id: 1, name: String::from("one") });
    items.insert(0, Item { id: 2, name: String::from("two") });
    let got = items.remove(1);
    io::println(got.name.as_str());
    io::println(items[0].name.as_str());

    let mut grid: Vec<Vec<i64>> = Vec::new();
    grid.push(Vec::new());
    grid[0].insert(0, 4);
    grid[0].insert(0, 8);
    grid[0].sort();
    show(&grid[0]);
    let _bad = v.remove(10);
}
"#;

const EXPECTED: &str = "-1\n2\n3\n5\n9\n9\ntrue\nfalse\n-1\n-0\n0\n1\nNaN\nfalse\ntrue\ntrue\n-7\n3\na\ntrue\na\nb\none\ntwo\n4\n8\n";

fn agree(source: &str) -> (String, String) {
    let ir = compile_source(source).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    (nout.stdout, native.render())
}

#[test]
fn vec_operations_agree() {
    let (stdout, stop) = agree(SOURCE);
    assert_eq!(stdout, EXPECTED);
    assert!(
        stop.contains("index out of bounds: the len is 4 but the index is 10"),
        "{stop}"
    );
}

#[test]
fn an_insertion_past_the_end_panics() {
    let source = "fn main() { let mut v: Vec<i64> = Vec::new(); v.insert(1, 0); }";
    let (_, stop) = agree(source);
    assert!(
        stop.contains("index out of bounds: the len is 0 but the index is 1"),
        "{stop}"
    );
}

/// The signed and unsigned orders of every word width, and 128 bits.
#[test]
fn every_integer_width_sorts_by_value() {
    let mut body = String::new();
    for (i, ty) in [
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
    ]
    .iter()
    .enumerate()
    {
        let low = if ty.starts_with('i') { "-3" } else { "1" };
        body.push_str(&format!(
            "let mut v{i}: Vec<{ty}> = Vec::new(); let a{i}: {ty} = 7; let b{i}: {ty} = {low}; \
             v{i}.push(a{i}); v{i}.push(b{i}); v{i}.sort(); \
             io::println(v{i}[0].to_string().as_str());\n"
        ));
    }
    let source = format!("use std::io;\nfn main() {{\n{body}}}");
    let (stdout, _) = agree(&source);
    assert_eq!(stdout, "-3\n-3\n-3\n-3\n-3\n-3\n1\n1\n1\n1\n1\n1\n");
}

#[test]
fn a_large_sort_agrees() {
    let source = "use std::io;
fn main() {
    let mut v: Vec<i64> = Vec::new();
    let mut i: i64 = 0;
    while i < 1000 { v.push((i * 7919) % 1009); i += 1; }
    v.sort();
    io::println(v[0].to_string().as_str());
    io::println(v[999].to_string().as_str());
}";
    agree(source);
}

/// STD-10.14: text by its UTF-8 bytes, as in conformance `run/vec-sort-text`.
#[test]
fn text_sorts_by_its_bytes() {
    let (stdout, _) = agree(
        r#"use std::io;

fn main() {
    let mut v: Vec<String> = Vec::new();
    v.push(String::from("é"));
    v.push(String::from("z"));
    v.push(String::from("ab"));
    v.push(String::from("a"));
    v.push(String::from("Z"));
    v.push(String::from("😀"));
    v.push(String::from(""));
    v.push(String::from("a"));
    v.sort();
    let mut i: usize = 0;
    while i < v.len() {
        io::println(v[i].as_str());
        i += 1;
    }
    let mut s: Vec<&str> = Vec::new();
    s.push("b");
    s.push("B");
    s.push("a");
    s.sort();
    let mut j: usize = 0;
    while j < s.len() {
        io::println(s[j]);
        j += 1;
    }
}
"#,
    );
    assert_eq!(stdout, "\nZ\na\na\nab\nz\né\n😀\nB\na\nb\n");
}
