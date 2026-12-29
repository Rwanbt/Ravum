//! G-5.12 and TYP-7.2 on constants: what is not a value of the type is refused.

use ravum_lang_sema::loader::{load_package_with_parse_cache, LoadOptions, ParseCache};
use ravum_lang_sema::{check, CheckOptions};

fn codes(constant: &str) -> Vec<String> {
    let path = std::env::temp_dir().join(format!(
        "rv-const-types-{}-{:?}.rv",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::write(&path, format!("const {constant};\nfn main() {{}}\n")).unwrap();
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
    let program = package.program.as_ref().expect("parsed program");
    let result = check(program, &package.sources, &CheckOptions::default());
    let mut codes: Vec<_> = result.diags.iter().map(|d| d.code.to_string()).collect();
    codes.dedup();
    codes
}

#[test]
fn values_outside_the_type_are_refused() {
    for constant in [
        "M: u32 = !0 + 1",
        "M: u32 = 0 - 1",
        "M: u32 = !0 * 2",
        "M: u32 = !0 << 1u32",
        "M: u32 = 1 >> 32u32",
        "M: u8 = 0 << 8u32",
        "M: u8 = 3 << 7u32",
        "M: u128 = -1i32 as u128 + 1",
        "M: u128 = 340282366920938463463374607431768211455 * 2",
        "M: u128 = 3 << 127u32",
        "M: u32 = 1 / 0",
    ] {
        assert_eq!(codes(constant), ["E-TYP-CONST"], "{constant}");
    }
}

#[test]
fn an_unsigned_value_is_never_negated() {
    for constant in [
        "M: u32 = -1u32",
        "M: u32 = -5",
        "M: u32 = -(5u32 - 1)",
        "M: u32 = -(0u32 + 0)",
        "M: u128 = -!0u128",
        "M: char = !'a'",
    ] {
        assert_eq!(codes(constant), ["E-TYP-MISMATCH"], "{constant}");
    }
}

/// D-19-2 and G-5.12, for every signed width.
#[test]
fn the_minimum_divided_by_minus_one_is_refused() {
    for (ty, min) in [
        ("i8", "-128"),
        ("i16", "-32768"),
        ("i32", "-2147483648"),
        ("i64", "-9223372036854775808"),
        ("i128", "-170141183460469231731687303715884105728"),
        ("isize", "-9223372036854775808"),
    ] {
        for op in ["/", "%"] {
            let constant = format!("M: {ty} = {min} {op} -1");
            assert_eq!(codes(&constant), ["E-TYP-CONST"], "{constant}");
            let neighbour = format!("M: {ty} = ({min} + 1) {op} -1");
            assert_eq!(codes(&neighbour), Vec::<String>::new(), "{neighbour}");
        }
    }
}

/// G-5.12 (DEC-1229-1): a left shift that loses bits is refused at every width.
#[test]
fn a_left_shift_that_loses_bits_is_refused() {
    for constant in [
        "M: u8 = 2 << 7u32",
        "M: i8 = 1 << 7u32",
        "M: i8 = -3 << 6u32",
        "M: i64 = 1 << 63u32",
        "M: i128 = 1 << 127u32",
        "M: i128 = 3 << 127u32",
        "M: i128 = 5 << 126u32",
        "M: i128 = -3 << 126u32",
        "M: i128 = -170141183460469231731687303715884105728 << 1u32",
        "M: u128 = 2 << 127u32",
        "M: u128 = 3 << 127u32",
        "M: u128 = 5 << 126u32",
        "M: u128 = 6 << 126u32",
        "M: u128 = !0 << 1u32",
        "M: u128 = 170141183460469231731687303715884105728 << 1u32",
    ] {
        assert_eq!(codes(constant), ["E-TYP-CONST"], "{constant}");
    }
}

#[test]
fn a_left_shift_that_keeps_the_value_is_accepted() {
    for constant in [
        "M: u8 = 1 << 7u32",
        "M: i8 = -1 << 7u32",
        "M: i8 = 1 << 6u32",
        "M: i64 = -1 << 63u32",
        "M: i128 = 1 << 126u32",
        "M: i128 = -1 << 127u32",
        "M: i128 = -2 << 126u32",
        "M: i128 = 0 << 127u32",
        "M: u128 = 1 << 127u32",
        "M: u128 = 3 << 126u32",
        "M: u128 = !0 << 0u32",
        "M: u128 = 0 << 127u32",
    ] {
        assert_eq!(codes(constant), Vec::<String>::new(), "{constant}");
    }
}
