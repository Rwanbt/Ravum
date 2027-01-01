//! `W-TYP-CERTAIN-PANIC` and `--facts`: what is reported must fail at run time;
//! anything that might not be reached or might not fail is left out.

use ravum_lang_sema::certain_faults::{certain_faults, CertainFault, FaultKind, REQUIRES_BUDGET};
use ravum_lang_sema::loader::{load_package_with_parse_cache, LoadOptions, ParseCache};
use ravum_lang_sema::syntax::diag::{Severity, CERTAIN_PANIC_CODE};
use ravum_lang_sema::{check, CheckOptions, CheckResult};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn checked(source: &str) -> CheckResult {
    let path = std::env::temp_dir().join(format!(
        "rv-facts-{}-{}.rv",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, source).expect("write source");
    let package = load_package_with_parse_cache(
        &path,
        &LoadOptions {
            locked: false,
            overrides: Default::default(),
            file_ids: None,
        },
        &mut ParseCache::default(),
    );
    let _ = std::fs::remove_file(&path);
    assert!(!package.diags.has_errors(), "{:?}", package.diags);
    check(
        package.program.as_ref().expect("parsed program"),
        &package.sources,
        &CheckOptions::default(),
    )
}

/// The faults of an accepted program, which `check` must report as warnings.
fn faults(source: &str) -> Vec<CertainFault> {
    let result = checked(source);
    let warned: Vec<_> = result
        .diags
        .iter()
        .filter(|d| d.code == CERTAIN_PANIC_CODE)
        .map(|d| (d.severity, d.span, d.message.clone()))
        .collect();
    let checked = result
        .checked
        .unwrap_or_else(|| panic!("{source}\n{:?}", result.diags));
    let faults = certain_faults(&checked);
    let expected: Vec<_> = faults
        .iter()
        .map(|f| (Severity::Warning, f.span, f.message.clone()))
        .collect();
    assert_eq!(warned, expected, "{source}");
    faults
}

fn kinds(source: &str) -> Vec<FaultKind> {
    faults(source).iter().map(|f| f.kind).collect()
}

fn in_main(body: &str) -> String {
    format!("fn main() {{\n{body}\n}}\n")
}

#[test]
fn reports_each_kind() {
    use FaultKind::*;
    let cases = [
        ("let _a = 1 / 0;", DivisionByZero),
        ("let z = 2 - 2; let _a = 7 % z;", RemainderByZero),
        ("let mut x = 4; x /= 0;", DivisionByZero),
        ("let _a = 127i8 + 1i8;", ArithmeticOverflow),
        ("let a: u32 = 1; let _b = a - 2;", ArithmeticOverflow),
        ("let _a: usize = 0 - 1;", ArithmeticOverflow),
        ("let m: i8 = -128; let _a = -m;", ArithmeticOverflow),
        ("let m: i8 = -128; let _a = m / -1;", ArithmeticOverflow),
        ("let m: i8 = -128; let _a = m % -1;", ArithmeticOverflow),
        ("let _a = 1i32 << 32u32;", ShiftOverflow),
        ("let a: [i64; 2] = [1, 2]; let _b = a[5];", IndexOutOfBounds),
        (
            "let mut a: [i64; 2] = [1, 2]; let i: usize = 2; a[i] = 3;",
            IndexOutOfBounds,
        ),
        ("{ let _a = 1 / 0; }", DivisionByZero),
    ];
    for (body, kind) in cases {
        assert_eq!(kinds(&in_main(body)), [kind], "{body}");
    }
}

#[test]
fn reports_constants_and_false_requires() {
    let source = "const ZERO: i64 = 0;
fn half(n: i64) -> i64 effects()
    requires n % 2 == 0
    requires n > ZERO
{
    return n / 2;
}
fn main() {
    let _a = 1 / ZERO;
    let _b = half(3);
    let _c = half(-4);
    let _d = half(4);
}
";
    let found = faults(source);
    let kinds: Vec<_> = found.iter().map(|f| f.kind).collect();
    use FaultKind::*;
    assert_eq!(kinds, [DivisionByZero, RequiresFalse, RequiresFalse]);
    assert!(
        found[1].message.contains("n % 2 == 0"),
        "{}",
        found[1].message
    );
    assert_eq!(found[1].function, "main");
}

#[test]
fn stays_silent_when_failure_is_not_certain() {
    let cases = [
        // Conditional parts.
        "let f = false; if f { let _a = 1 / 0; }",
        "let n = 3; match n { 3 => {} _ => { let _a = 1 / 0; } }",
        "let f = false; let _a = f && 1 / 0 == 0;",
        "for _i in 0..0 { let _a = 1 / 0; }",
        "let mut i = 0; while i > 0 { let _a = 1 / 0; i -= 1; }",
        // After something that jumps over the rest.
        "let f = true; if f { return; } let _a = 1 / 0;",
        "let f = true; let _x = match f { true => 1, false => { return; } }; let _a = 1 / 0;",
        "loop {} let _a = 1 / 0;",
        "return; let _a = 1 / 0;",
        "panic(\"stop\"); let _a = 1 / 0;",
        "for _i in 0..3 { return; } let _a = 1 / 0;",
        // Not a constant.
        "let mut d = 0; d += 1; let _a = 1 / d;",
        "let a: [i64; 2] = [1, 2]; let mut i: usize = 5; i = 1; let _b = a[i];",
        "let d = 0; { let d = 1; let _a = 1 / d; } let _u = d;",
        // Does not fail.
        "let _a = 127i8 - 1i8 + 1i8;",
        "let _a: i8 = -128;",
        "let _a = 1i8 << 7u32;",
        "let _a = 1.0 / 0.0;",
        "let a: [i64; 2] = [1, 2]; let _b = a[1];",
        "let _a = 1u128 << 127u32;",
        "let a: u128 = 170141183460469231731687303715884105727; let _b = a + a;",
        "let _a = 7i32.wrapping_add(2147483647);",
    ];
    for body in cases {
        assert_eq!(kinds(&in_main(body)), [], "{body}");
    }
}

#[test]
fn a_try_closes_the_walk() {
    let source = "fn get() -> Result<i64, Error> { return Result::Ok(1); }
fn f() -> Result<i64, Error> {
    let v = get()?;
    return Result::Ok(v + 1 / 0);
}
fn main() { let _r = f(); }
";
    assert_eq!(kinds(source), []);
}

#[test]
fn requires_needs_the_constants_it_reads() {
    let source = "const n: i64 = 1;
fn f(n: i64, m: i64) -> i64 effects()
    requires n > 5 || m > 0
{
    return n + m;
}
fn main() {
    let mut x: i64 = 9;
    x += 0;
    let _a = f(x, 0);
    let _b = f(9, x);
    let _c = f(x, 1);
}
";
    assert_eq!(kinds(source), []);
}

#[test]
fn methods_and_modules_are_read_and_ordered() {
    let source = "struct S { v: i64 }
impl S {
    fn bad(&self) -> i64 effects() { return self.v + 1 / 0; }
}
mod m {
    pub fn bad() -> i64 effects() { return 1 % 0; }
}
fn main() {}
";
    use FaultKind::*;
    assert_eq!(kinds(source), [DivisionByZero, RemainderByZero]);
}

/// The checker folds constants as `i128`: none of these values may be taken
/// from it.
#[test]
fn constants_without_a_certain_value_are_not_followed() {
    let source = "const BIG: u128 = 340282366920938463463374607431768211455;
const M: u32 = !0;
const CAST: u128 = -1i32 as u128;
const N: u8 = !0u8;
const Z: u32 = !0 / 2;
const BOOL: bool = !0u32 > 5;
fn f(n: u8) -> u8 effects()
    requires n > 100
{
    return n;
}
fn g(n: u32) -> u32 effects()
    requires n > M
    requires BOOL
{
    return n;
}
fn main() {
    let _a = BIG - 1;
    let _b = M - 1;
    let _c = CAST - 1;
    let _d = f(N);
    let _e = 10 / Z;
    let derived = M - 1;
    let _h = 10 / (derived - derived);
    let _i = g(1);
}
";
    assert_eq!(kinds(source), []);
}

#[test]
fn a_program_with_an_error_is_not_warned() {
    let result = checked("fn main() {\n    let _a = 1 / 0;\n    let _b: bool = 1;\n}\n");
    assert!(result.diags.has_errors());
    assert!(result.diags.iter().all(|d| d.code != CERTAIN_PANIC_CODE));
}

#[test]
fn the_warning_only_takes_free_places_of_the_budget() {
    let body = "let _a = 1 / 0;\n".repeat(150) + "let unused = 1;\n";
    let result = checked(&in_main(&body));
    assert!(!result.diags.has_errors(), "{:?}", result.diags);
    let codes: Vec<&str> = result.diags.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes.len(), 100);
    assert_eq!(
        codes.iter().filter(|c| **c == CERTAIN_PANIC_CODE).count(),
        99
    );
    assert!(codes.contains(&"W-OWN-UNUSED-VARIABLE"));
}

/// `fn f` with `clauses` true clauses before the false one, called `calls` times.
fn requires_program(param: &str, clauses: usize, calls: usize) -> String {
    format!(
        "fn f({param}: i64) -> i64 effects()\n{}    requires {param} > 5\n{{\n    return {param};\n}}\n{}",
        format!("    requires {param} < 9\n").repeat(clauses),
        in_main(&"let _a = f(1);\n".repeat(calls))
    )
}

#[test]
fn a_call_has_a_bounded_budget_for_its_clauses() {
    // One unit for the parameter; five per clause (the contract, three nodes
    // and one name).
    let fitting = (REQUIRES_BUDGET - 1) / 5 - 1;
    assert_eq!(faults(&requires_program("n", fitting, 3)).len(), 3);
    assert!(faults(&requires_program("n", fitting + 1, 3)).is_empty());
    assert!(faults(&requires_program("n", 8000, 3)).is_empty());
    let long = "n".repeat(64 * REQUIRES_BUDGET);
    assert!(faults(&requires_program(&long, 0, 3)).is_empty());
}

#[test]
fn only_the_kept_faults_get_a_message_and_it_is_short() {
    let param = "p".repeat(1000);
    let found = faults(&requires_program(&param, 0, 500));
    assert_eq!(found.len(), 100);
    assert!(
        found.iter().all(|f| f.message.len() < 300),
        "{:?}",
        found[0]
    );
    assert!(found[0].message.contains("ppp..., false"), "{:?}", found[0]);
    assert!(found.windows(2).all(|w| w[0].span.start < w[1].span.start));
}
