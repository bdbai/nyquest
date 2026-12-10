//! URL parsing and manipulation support for nyquest backends.
//!
//! This module defines the data transfer object ([`ParsedUrl`]) and the backend
//! capability trait ([`AnyUrlBackend`]) used by the `nyquest::Url` facade.
//!
//! Backends are intentionally stateless here: each call takes or returns owned
//! data, so no per-URL handle or caching protocol is required on the backend
//! side. The `nyquest` facade owns the returned [`ParsedUrl`] and exposes all
//! user-facing helpers (port normalization, query building, `Display`).
//!
//! All of this is gated behind the `url` cargo feature.

use crate::{Error, Result};

/// Normalized URL components as returned by a backend.
///
/// `port` is `None` when the port is missing **or** equals the well-known
/// default for the scheme (see [`known_default_port`]). This normalization
/// papers over platform differences (e.g. WinRT synthesizes default ports
/// while `NSURL.port` is `nil` when missing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    /// Normalized serialization of the URL (suitable for requests/logging).
    pub href: String,
    /// Lowercased scheme without trailing `:`, e.g. `https`.
    pub scheme: String,
    /// Username in userinfo, if present.
    pub username: Option<String>,
    /// Password in userinfo, if present.
    pub password: Option<String>,
    /// Host without port or brackets (punycode when the backend supports IDN).
    pub host: String,
    /// Explicit non-default port, if any. `None` means missing or default.
    pub port: Option<u16>,
    /// Path component, always starting with `/` when the backend provides one.
    /// May be empty when the backend has no path notion.
    pub path: String,
    /// Query without leading `?`, if present.
    pub query: Option<String>,
    /// Fragment without leading `#`, if present.
    pub fragment: Option<String>,
}

/// Backend capability for URL handling.
///
/// Implemented once per backend crate and gated behind the `url` feature.
/// All fallible operations map platform failures to [`Error::InvalidUrl`] or
/// [`Error::Io`]; component extraction itself never fails because backends
/// return the fully populated [`ParsedUrl`] DTO.
pub trait AnyUrlBackend: Send + Sync + 'static {
    /// Parses `s` as an absolute URL.
    fn parse_url(&self, s: &str) -> Result<ParsedUrl>;
    /// Resolves `relative` against an already-parsed `base_href`.
    ///
    /// When `relative` is absolute, it replaces the base (RFC 3986).
    fn join_url(&self, base_href: &str, relative: &str) -> Result<ParsedUrl>;
    /// Percent-encodes a single URL component (infallible).
    fn escape_component(&self, s: &str) -> String;
    /// Reverses [`AnyUrlBackend::escape_component`].
    fn unescape_component(&self, s: &str) -> Result<String>;
}

/// Returns the well-known default port for `scheme`, if any.
///
/// Currently covers `http`/`ws` → 80, `https`/`wss` → 443, `ftp` → 21.
/// Comparison is ASCII case-insensitive; callers should already store
/// lowercased schemes.
#[doc(hidden)]
pub fn known_default_port(scheme: &str) -> Option<u16> {
    if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("ws") {
        Some(80)
    } else if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("wss") {
        Some(443)
    } else if scheme.eq_ignore_ascii_case("ftp") {
        Some(21)
    } else {
        None
    }
}

/// Normalizes `port` against `scheme`: returns `None` when the port is missing
/// or equals the well-known default for the scheme.
#[doc(hidden)]
pub fn normalize_port(scheme: &str, port: Option<u16>) -> Option<u16> {
    match (port, known_default_port(scheme)) {
        (Some(p), Some(default)) if p == default => None,
        (p, _) => p,
    }
}

/// Splits an explicit port string into `Option<u16>`, mapping empty to `None`.
#[doc(hidden)]
pub fn parse_port_opt(s: Option<&str>) -> Result<Option<u16>> {
    match s {
        None => Ok(None),
        Some("") => Ok(None),
        Some(s) => s.parse::<u16>().map(Some).map_err(|_| Error::InvalidUrl),
    }
}
