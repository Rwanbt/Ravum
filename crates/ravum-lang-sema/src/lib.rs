//! Ravum semantic analysis: resolution, type checking, ownership/borrowing,
//! effect inference and profile enforcement.
//!
//! The public entry point is [`check`]. A successful result is a
//! [`facts::CheckedProgram`] that the code generator may consume; a failed result
//! carries diagnostics and no checked program.

#![forbid(unsafe_code)]

pub mod builtins;
pub mod certain_faults;
pub mod check;
pub mod contracts;
pub mod deprecation;
pub mod effects;
pub mod facts;
pub mod loader;
mod thread_traps;
/// Numeric parsing shared with the standalone publication backend.
pub mod number_parse {
    include!("number_parse_impl.rs");
    pub const RUST_SOURCE: &str = include_str!("number_parse_impl.rs");

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn strict_decimal_grammar() {
            for invalid in [
                "",
                "+",
                "--1",
                " 1",
                "1\u{a0}",
                "1_0",
                "0x1",
                "１",
                "9223372036854775808",
            ] {
                assert!(rv_parse_i64(invalid).is_err(), "{invalid:?}");
            }
            assert_eq!(rv_parse_i64("+0042"), Ok(42));
            assert_eq!(rv_parse_i64("-9223372036854775808"), Ok(i64::MIN));
            // The message is printed by both engines: each failure has its own.
            assert_eq!(
                rv_parse_i64("-9223372036854775809"),
                Err("number too small to fit in target type")
            );
            for invalid in [
                "",
                " 1.5",
                "1.5\u{a0}",
                ".5",
                "1.",
                "1.e2",
                "1e+",
                "1e2e3",
                "1_0",
                "1e309",
                "-1e309",
                "infjunk",
            ] {
                assert!(rv_parse_f64(invalid).is_err(), "{invalid:?}");
            }
            assert_eq!(rv_parse_f64("+1.25E2"), Ok(125.0));
            assert_eq!(rv_parse_f64("-InFiNiTy"), Ok(f64::NEG_INFINITY));
            assert!(rv_parse_f64("+NaN").unwrap().is_nan());
            assert_eq!(
                rv_parse_f64("-1e-400").unwrap().to_bits(),
                (-0.0f64).to_bits()
            );
        }
    }
}
mod own;
pub mod reload;

pub use own::{check_ownership, copy_types, held_params, holds_resource, is_copy_type};
pub mod resolve;
mod rtstack;
mod suggest;
mod threads;
mod traps;
pub mod typeck;
pub mod types;
/// Bounded deterministic UI queue shared with generated Rust and IR/JIT hosts.
pub mod ui_runtime;

pub use check::{
    check, check_entry_with_timings, check_with_entry, check_with_timings, PhaseTimings,
};
pub use facts::{
    CallTarget, CheckOptions, CheckResult, CheckedProgram, ConstInfo, Effect, EffectSet, EnumInfo,
    FnSig, MethodTarget, Profile, Resolution, StructInfo, VariantInfo, VariantKind,
};
pub use loader::{load_package, load_package_with_parse_cache, LoadedPackage, ParseCache};
pub use types::Type;

pub use ravum_lang_syntax as syntax;
