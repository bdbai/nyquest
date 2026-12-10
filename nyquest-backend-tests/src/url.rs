//! Conformance tests for the `url` feature, segregated by area.
//!
//! These tests run against whichever backend is enabled and assert only the
//! normalized behavior all backends share. Known divergences are documented
//! inline and intentionally not asserted:
//!
//! - IDN/punycode rendering of non-ASCII hosts (best-effort per backend,
//!   depending on the platform/libcurl build).
//! - Trailing-slash normalization of bare hosts (`http://example.com` vs
//!   `http://example.com/`).
//! - Case normalization of scheme/host and hex case in escapes.
//! - Empty query vs missing query (`?` with nothing after it).

mod escape;
mod join;
mod parse;
mod query;
