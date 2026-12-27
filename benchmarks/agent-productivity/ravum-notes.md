# Ravum for Rust programmers (short notes)

Ravum looks like Rust. The differences that matter:

- No macros (`println!`, `format!`, `vec!`), no closures, no iterators (`iter`, `map`, `filter`, `sum`, `position`), no traits, no `#[derive]`, no `impl Trait`, no `if let`, no `while let`, no `let ... else`.
- Modules are imported and called with `::`: `use std::env;`, `use std::io;`, `use std::string;`, `use std::thread;`, `use std::sync;`.
- Output: `io::print(&s)`, `io::println(&s)`. Numbers: `io::println(&n.to_string())`.
- Arguments: `let args = env::args();` is a `Vec<String>`; `args[0]` is the program name.
- Errors: `fn main() -> Result<(), Error>`, `Err(Error::new("message"))` exits with code 1, `?` works.
- Text: there is no `+` on strings; build with `let mut s = String::from("a"); s.push_str(&t);`. Compare with `==` between two texts of the same reference level: `items[i].name == *name` when `name: &String`. Methods: `split(":") -> Vec<String>`, `strip_prefix("x:") -> Option<String>`, `starts_with`, `len`, `clone`, `parse_i64`; also `string::parse_i64(&s)?`.
- `Vec<T>`: `new`, `push`, `pop`, `len`, `is_empty`, `clone`, `v[i]` with `i: usize`. There is no `remove`, `insert`, `get`, `last`, `sort`, `contains`, `swap`. Write loops with `while`.
- A value that owns heap data cannot be moved out of `v[i]`; read a field, borrow (`&v[i]`) or `.clone()`.
- `&mut T` is not turned into `&T` automatically: write `f(&*x)`.
- `==` is only defined on scalars and text, not on `Option`, enums or structs: use `match`.
- `match` must be exhaustive. User enum variants are written qualified (`State::Paid(n)`).
- `let` is a statement, not an expression; if a type cannot be inferred, annotate it (`let v: Vec<i64> = Vec::new();`).
- Threads: `thread::spawn(f, arg)` where `f` is a named function with exactly one parameter; returns `JoinHandle<R>`; `thread::join(h)`.
- Channels: `let c: Channel<T> = sync::channel(); let tx = sync::sender(&c); let tx2 = sync::clone_sender(&tx); let rx = sync::receiver(c); sync::send(&tx, v)` returns `bool`; `sync::recv(&rx)` returns `Option<T>`, `None` once every sender is destroyed (`drop(tx)` destroys one).
