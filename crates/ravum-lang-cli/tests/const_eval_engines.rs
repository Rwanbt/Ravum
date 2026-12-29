//! Constants of every integer type have the value of the type, and `rustc`,
//! the IR interpreter and Cranelift print the same bytes. Unsigned constants
//! used to be folded as signed `i128` (wrong values, or `rustc` E0600).

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const U32_MAX: &str = "4294967295";
const U128_MAX: &str = "340282366920938463463374607431768211455";

const I128_MIN: &str = "-170141183460469231731687303715884105728";
const TWO_126: &str = "85070591730234615865843651857942052864";

/// Left shifts of 128-bit values that lose bits: `(type, left, amount, value)`.
const LOSSY: &[(&str, &str, u32, &str)] = &[
    ("i128", "1", 127, I128_MIN),
    ("i128", "3", 127, I128_MIN),
    ("i128", "5", 126, TWO_126),
    ("u128", "2", 127, "0"),
    ("u128", "5", 126, TWO_126),
    ("u128", "170141183460469231731687303715884105728", 1, "0"),
];

/// `(type, constant expression, printed value)`.
const CASES: &[(&str, &str, &str)] = &[
    ("u8", "!0u8", "255"),
    ("u16", "!0", "65535"),
    ("u32", "!0", U32_MAX),
    ("u64", "!0", "18446744073709551615"),
    ("u128", "!0", U128_MAX),
    ("usize", "!0", "18446744073709551615"),
    ("i8", "!0", "-1"),
    ("u128", "-1i32 as u128", U128_MAX),
    ("u64", "-1i32 as u64", "18446744073709551615"),
    ("u128", "340282366920938463463374607431768211455", U128_MAX),
    (
        "u128",
        "340282366920938463463374607431768211455 - 1",
        "340282366920938463463374607431768211454",
    ),
    (
        "u128",
        "200000000000000000000000000000000000000 / 2",
        "100000000000000000000000000000000000000",
    ),
    (
        "u128",
        "340282366920938463463374607431768211454 + 1",
        U128_MAX,
    ),
    (
        "u128",
        "(-1i32 as u128) >> 1u32",
        "170141183460469231731687303715884105727",
    ),
    (
        "u128",
        "1 << 127u32",
        "170141183460469231731687303715884105728",
    ),
    ("u32", "!0 / 2", "2147483647"),
    ("u32", "!0 - 1", "4294967294"),
    ("u32", "!0 % 10", "5"),
    ("u32", "!0 >> 1u32", "2147483647"),
    ("u32", "!0 ^ 5", "4294967290"),
    ("u32", "!0 & 5", "5"),
    ("u8", "1 << 7u32", "128"),
    ("u8", "300i32 as u8", "44"),
    (
        "i64",
        "340282366920938463463374607431768211455u128 as i64",
        "-1",
    ),
    ("bool", "!0u32 > 5", "true"),
    ("bool", "!0u32 == 4294967295", "true"),
    (
        "bool",
        "340282366920938463463374607431768211455u128 > 1u128",
        "true",
    ),
    (
        "bool",
        "340282366920938463463374607431768211455u128 <= 1u128",
        "false",
    ),
    ("i32", "-7 / 2", "-3"),
    ("i8", "!127", "-128"),
    ("i128", "1 + 1", "2"),
    (
        "i128",
        "-1 << 127u32",
        "-170141183460469231731687303715884105728",
    ),
];

fn source() -> String {
    let mut out = String::from("use std::io;\n");
    for (i, (ty, value, _)) in CASES.iter().enumerate() {
        out.push_str(&format!("const C{i}: {ty} = {value};\n"));
    }
    for (i, (ty, left, amount, _)) in LOSSY.iter().enumerate() {
        out.push_str(&format!("const L{i}: {ty} = {left} << {amount}u32;\n"));
    }
    out.push_str("fn main() -> () effects(io, alloc) {\n");
    for i in 0..CASES.len() {
        out.push_str(&format!("    io::println(&C{i}.to_string());\n"));
    }
    // Each shift as a constant, then computed at run time.
    for (i, (ty, left, amount, _)) in LOSSY.iter().enumerate() {
        out.push_str(&format!("    io::println(&L{i}.to_string());\n"));
        out.push_str(&format!(
            "    let mut v{i}: {ty} = {left};\n    v{i} <<= {amount}u32;\n"
        ));
        out.push_str(&format!("    io::println(&v{i}.to_string());\n"));
    }
    out.push_str("}\n");
    out
}

#[test]
fn constants_have_the_value_of_their_type_on_the_three_engines() {
    let source = source();
    let path = std::env::temp_dir().join(format!("rv-const-{}.rv", std::process::id()));
    std::fs::write(&path, &source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(
        out.status.success(),
        "rustc path failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let reference = String::from_utf8(out.stdout).unwrap();
    let printed: Vec<_> = reference.lines().collect();
    assert_eq!(printed.len(), CASES.len() + 2 * LOSSY.len(), "{reference}");
    let (folded, shifted) = printed.split_at(CASES.len());
    for ((ty, value, expected), got) in CASES.iter().zip(folded) {
        assert_eq!(got, expected, "const _: {ty} = {value};");
    }
    for ((ty, left, amount, expected), got) in LOSSY.iter().zip(shifted.chunks(2)) {
        assert_eq!(got, [*expected; 2], "{ty}: {left} << {amount}");
    }

    let ir = compile_source(&source).unwrap();
    let (interpreted, interpreter_output) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, native_output) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), "value () ()");
    assert_eq!(interpreted.render(), native.render());
    assert_eq!(interpreter_output.stdout, reference);
    assert_eq!(native_output.stdout, reference);
}
