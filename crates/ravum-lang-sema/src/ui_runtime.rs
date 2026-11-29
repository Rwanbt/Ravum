//! Bounded deterministic UI event queue shared by every Ravum backend.
//!
//! The implementation is included as a module here and embedded verbatim in
//! generated Rust through [`RUST_SOURCE`], so publication, IR and JIT execute the
//! same validation, limits and snapshot format.

include!("ui_runtime_impl.rs");

/// Self-contained Rust source embedded in the publication prelude.
pub const RUST_SOURCE: &str = include_str!("ui_runtime_impl.rs");

#[cfg(test)]
mod tests;
