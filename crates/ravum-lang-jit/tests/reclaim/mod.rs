//! Programs that only finish if the run heap is reclaimed: each allocates far
//! more than `HEAP_LIMIT` in total while keeping values alive across
//! collections in one particular way. The expected value checks them.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host_seeded, StdHost, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

/// `big()` is 64 KiB: 8,192 copies are twice the heap limit.
const PRELUDE: &str = r#"use std::io;
use std::sync;
use std::task;
use std::thread;
struct Named { name: String, n: i64 }
enum Item { Text(String), Number(i64) }
fn big() -> String effects(alloc) {
    let mut s: String = String::from("x");
    for i in 0..16 {
        let c: String = s.clone();
        s.push_str(c.as_str());
    }
    return s;
}
fn churn(b: &String, times: i64) -> i64 effects(alloc) {
    let mut n: i64 = 0;
    for i in 0..times {
        let c: String = b.clone();
        n += c.len() as i64;
    }
    return n / 65536;
}
"#;

/// (name, the body of `main` and its helpers, expected stdout).
pub const CASES: &[(&str, &str, &str)] = &[
    (
        "string_temporaries",
        r#"fn main() -> () effects(io, alloc) {
    let keep: String = String::from("keep");
    let b: String = big();
    let n: i64 = churn(&b, 8192);
    io::println(n.to_string().as_str());
    io::println(keep.as_str());
}"#,
        "8192\nkeep\n",
    ),
    (
        "vectors_and_wide_elements",
        r#"fn main() -> () effects(io, alloc, panic) {
    let mut a: Vec<i64> = Vec::new();
    let mut w: Vec<i128> = Vec::new();
    for i in 0..1024 { a.push(i as i64); w.push(i as i128); }
    let mut sum: i64 = 0;
    for k in 0..3000 {
        let c: Vec<i64> = a.clone();
        let d: Vec<i128> = w.clone();
        let j: usize = (k % 1024) as usize;
        sum += c[j] + (d[1023] as i64);
    }
    io::println(sum.to_string().as_str());
    io::println(a[1023].to_string().as_str());
}"#,
        "",
    ),
    (
        "borrows_and_slices_held_across_allocations",
        r#"fn last(s: &[String]) -> i64 effects(panic) { return s[s.len() - 1].len() as i64; }
fn hold(s: &[String], r: &String, b: &String) -> i64 effects(alloc, panic) {
    let n: i64 = churn(b, 8192);
    return n + last(s) + (r.len() as i64);
}
fn main() -> () effects(io, alloc, panic) {
    let b: String = big();
    let mut v: Vec<String> = Vec::new();
    v.push(String::from("first"));
    v.push(String::from("second"));
    let total: i64 = hold(v.as_slice(), &v[0], &b);
    io::println(total.to_string().as_str());
    for x in &v {
        let n: i64 = churn(&b, 2000);
        io::println(x.as_str());
    }
}"#,
        "8203\nfirst\nsecond\n",
    ),
    (
        "moves_into_containers_and_aggregates",
        r#"fn make(k: i64) -> Named effects(alloc) {
    let mut s: String = String::from("n");
    s.push_str(k.to_string().as_str());
    return Named { name: s, n: k };
}
fn main() -> () effects(io, alloc, panic) {
    let b: String = big();
    let kept: Named = make(1);
    let mut all: Vec<String> = Vec::new();
    let pair: (String, Item) = (String::from("left"), Item::Text(String::from("right")));
    let arr: [String; 2] = [String::from("a0"), String::from("a1")];
    let o: Option<String> = Some(String::from("some"));
    for i in 0..3 {
        let m: Named = make(i as i64);
        let n: i64 = churn(&b, 3000);
        all.push(m.name);
    }
    io::println(kept.name.as_str());
    for x in &all { io::println(x.as_str()); }
    match pair {
        (l, Item::Text(t)) => { io::println(l.as_str()); io::println(t.as_str()); }
        (l, Item::Number(x)) => io::println("number"),
    }
    io::println(arr[1].as_str());
    match o {
        Some(t) => io::println(t.as_str()),
        None => io::println("none"),
    }
}"#,
        "n1\nn0\nn1\nn2\nleft\nright\na1\nsome\n",
    ),
    (
        "maps_and_arenas",
        r#"fn main() -> () effects(io, alloc, panic) {
    let b: String = big();
    let mut m: Map<i64, String> = Map::new();
    let mut t: Map<String, i64> = Map::new();
    let mut w: Map<i128, String> = Map::new();
    let mut a: Arena<String> = Arena::new();
    let h: Handle<String> = a.insert(String::from("stays"));
    drop(w.insert(7i128, String::from("wide")));
    drop(t.insert(String::from("key"), 5));
    for i in 0..3000 {
        drop(m.insert((i % 2) as i64, b.clone()));
        let x: Handle<String> = a.insert(b.clone());
        drop(a.remove(x));
        let k: i128 = 9i128;
        drop(w.insert(k, b.clone()));
    }
    io::println(m.len().to_string().as_str());
    let seven: i128 = 7i128;
    match w.get(&seven) { Some(s) => io::println(s.as_str()), None => io::println("none") }
    match a.get(h) { Some(s) => io::println(s.as_str()), None => io::println("none") }
    for (k, v) in &t { io::println(k.as_str()); io::println(v.to_string().as_str()); }
}"#,
        "2\nwide\nstays\nkey\n5\n",
    ),
    (
        "recursion_keeps_each_frame",
        r#"fn deep(n: i64, b: &String) -> i64 effects(alloc) {
    let mine: String = n.to_string();
    let k: i64 = churn(b, 200);
    let below: i64 = if n == 0 { 0 } else { deep(n - 1, b) };
    return below + (mine.len() as i64) + k;
}
fn main() -> () effects(io, alloc) {
    let b: String = big();
    io::println(deep(60, &b).to_string().as_str());
}"#,
        "12312\n",
    ),
    (
        "channels_threads_and_results",
        r#"fn work(out: Sender<String>) -> String effects(io, thread, alloc) {
    let b: String = big();
    let mut i: i64 = 0;
    while i < 3 {
        let mut s: String = String::from("m");
        s.push_str(i.to_string().as_str());
        let sent: bool = sync::send(&out, s);
        let n: i64 = churn(&b, 3000);
        i += 1;
    }
    return String::from("done");
}
fn echo(text: String) -> String effects(alloc) {
    let b: String = big();
    let n: i64 = churn(&b, 3000);
    return text;
}
fn main() -> () effects(io, thread, alloc) {
    let c: Channel<String> = sync::channel();
    let tx: Sender<String> = sync::sender(&c);
    let rx: Receiver<String> = sync::receiver(c);
    let p: JoinHandle<String> = thread::spawn(work, tx);
    let q: JoinHandle<String> = thread::spawn(echo, String::from("arg"));
    let b: String = big();
    let n: i64 = churn(&b, 3000);
    let mut open: bool = true;
    while open {
        match sync::recv(&rx) {
            Some(v) => io::println(v.as_str()),
            None => { open = false; }
        }
        let k: i64 = churn(&b, 2000);
    }
    io::println(thread::join(p).as_str());
    io::println(thread::join(q).as_str());
}"#,
        "m0\nm1\nm2\ndone\narg\n",
    ),
    (
        "tasks_and_futures",
        r#"async fn say(text: String) -> () effects(io, async, alloc) {
    let b: String = big();
    let n: i64 = churn(&b, 2000);
    task::yield_now().await;
    let k: i64 = churn(&b, 2000);
    io::println(text.as_str());
}
async fn tail(text: String) -> String effects(async) { return text; }
async fn run() -> () effects(io, async, alloc) {
    let later: String = String::from("stored");
    let f = tail(later);
    task::spawn(say(String::from("one")));
    task::spawn(say(String::from("two")));
    let b: String = big();
    let n: i64 = churn(&b, 3000);
    say(String::from("main")).await;
    io::println(f.await.as_str());
}
fn main() -> () effects(io, async, alloc) {
    task::block_on(run());
}"#,
        "",
    ),
    (
        "only_a_stack_aggregate_names_the_value",
        r#"fn make(k: i64) -> String effects(alloc) { return k.to_string(); }
fn main() -> () effects(io, alloc, panic) {
    let b: String = big();
    let mut slots: [String; 4] = [make(0), make(0), make(0), make(0)];
    for i in 0..4 {
        let j: usize = i as usize;
        slots[j] = make(i as i64);
    }
    let n: i64 = churn(&b, 8192);
    for i in 0..4 {
        let j: usize = i as usize;
        io::println(slots[j].as_str());
    }
}"#,
        "0\n1\n2\n3\n",
    ),
    (
        "only_a_pending_task_or_thread_names_the_value",
        r#"async fn say(text: String) -> () effects(io, async) { io::println(text.as_str()); }
fn queue(k: i64) -> () effects(io, async, alloc) { task::spawn(say(k.to_string())); }
async fn run() -> () effects(io, async, alloc) {
    for i in 0..4 { queue(i as i64); }
    let b: String = big();
    let n: i64 = churn(&b, 8192);
}
fn echo(text: String) -> String { return text; }
fn start(k: i64) -> JoinHandle<String> effects(thread, alloc) { return thread::spawn(echo, k.to_string()); }
fn main() -> () effects(io, async, thread, alloc) {
    task::block_on(run());
    let b: String = big();
    let p: JoinHandle<String> = start(10);
    let q: JoinHandle<String> = start(11);
    let r: JoinHandle<String> = start(12);
    let s: JoinHandle<String> = start(13);
    let n: i64 = churn(&b, 8192);
    io::println(thread::join(p).as_str());
    io::println(thread::join(q).as_str());
    io::println(thread::join(r).as_str());
    io::println(thread::join(s).as_str());
}"#,
        "0\n1\n2\n3\n10\n11\n12\n13\n",
    ),
];

/// Run every case on both engines: same outcome and output, the expected
/// ones where given.
pub fn check_all() {
    for (name, body, want) in CASES {
        let ir = compile_source(&format!("{PRELUDE}{body}\n"))
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let host = || StdHost::new(vec!["reclaim".into()]);
        let jit = compile(&ir).unwrap();
        // Several schedules: which fiber is not yet started, parked or
        // ended at a collection depends on the seed.
        for seed in 0..6 {
            let (r, out) = run_with_host_seeded(&ir, "main", DEFAULT_STEPS * 10, &mut host(), seed);
            assert_eq!(
                r.render(),
                "value () ()",
                "{name}: interpreter, seed {seed}"
            );
            let (rj, outj) = jit.run_with_host_seeded("main", DEFAULT_FUEL, &mut host(), seed);
            assert_eq!(rj.render(), r.render(), "{name}: jit, seed {seed}");
            assert_eq!(outj.stdout, out.stdout, "{name}: jit output, seed {seed}");
            if !want.is_empty() {
                assert_eq!(out.stdout, *want, "{name}, seed {seed}");
            }
            assert!(!out.stdout.is_empty(), "{name}");
        }
    }
}
