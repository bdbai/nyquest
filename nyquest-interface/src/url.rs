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

use std::borrow::Cow;
use std::ops::Deref;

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
///
/// Reference-like handles (`&T`, `Box<T>`, `Arc<T>`, including trait objects
/// such as `Box<dyn AnyUrlBackend>`) automatically implement this trait
/// through the blanket [`Deref`](std::ops::Deref) forwarding impl below, so
/// the `nyquest::Url` facade can store them directly as a single handle type.
/// The trait intentionally carries no `'static` bound so short-lived borrows
/// (e.g. `&backend` for a locally held backend value) can serve as handles;
/// global registration still requires `'static` backends through the
/// registration machinery.
///
/// Query manipulation is expressed on whole URLs rather than bare query
/// strings because most platform APIs only manipulate query parameters on a
/// URL object (`NSURLComponents.queryItems`, `Url::query_pairs_mut`,
/// `Uri.QueryParsed`, `CURLUPART_QUERY`): there is no standalone
/// query-string handle to share. Backends without native query support
/// (WinHTTP) fall back to `form_urlencoded` on the extracted query string.
pub trait AnyUrlBackend: Send + Sync {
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
    /// Decodes the query of an already-parsed URL into pairs.
    ///
    /// `+` means space, `%XX` is percent-decoded, matching
    /// `application/x-www-form-urlencoded`, except for the platform
    /// differences noted below.
    ///
    /// # Platform differences
    ///
    /// Backends keep their native decoders as-is:
    /// - NSURLSession (`NSURLComponents.queryItems`) follows RFC 3986: a
    ///   literal `+` stays `+` and does **not** mean space.
    fn query_pairs(&self, url: &ParsedUrl) -> Vec<(String, String)>;
    /// Returns a copy of `base` with its query replaced by `pairs`.
    ///
    /// `pairs` is a slice of owned-or-borrowed strings so the facade can pass
    /// caller-held storage without cloning key/value bytes: `Cow::Borrowed`
    /// borrows, `Cow::Owned` moves. An empty slice removes the query. The
    /// fragment is dropped.
    /// Encoding follows `application/x-www-form-urlencoded` (space becomes
    /// `+`), except for the platform differences noted below.
    ///
    /// # Platform differences
    ///
    /// Backends keep their native encoders as-is:
    /// - curl (`curl_easy_escape`) and WinRT (`Uri.EscapeComponent`) follow
    ///   RFC 3986 for `*`/`~`: `*` becomes `%2A` (form keeps `*`) and `~`
    ///   stays unescaped (form requires `%7E`).
    /// - NSURLSession (`NSURLQueryItem`) follows RFC 3986 for `+`/space:
    ///   `+` stays literal (form requires `%2B`) and space becomes `%20`
    ///   (form requires `+`).
    fn with_query_pairs(
        &self,
        base: &ParsedUrl,
        pairs: &[(Cow<'_, str>, Cow<'_, str>)],
    ) -> Result<ParsedUrl>;
}

/// Blanket forwarding impl for reference-like backend handles.
///
/// Any `T` that dereferences to a URL-capable backend (including `?Sized`
/// targets, so `dyn AnyUrlBackend` itself qualifies) implements
/// [`AnyUrlBackend`] by forwarding each call to its target. This covers
/// `&T`, `Box<T>`, `Arc<T>`, and trait-object handles such as
/// `Box<dyn AnyUrlBackend>` without backend crates writing extra impls.
impl<T, U> AnyUrlBackend for T
where
    T: Deref<Target = U> + Send + Sync,
    U: AnyUrlBackend + ?Sized,
{
    fn parse_url(&self, s: &str) -> Result<ParsedUrl> {
        self.deref().parse_url(s)
    }
    fn join_url(&self, base_href: &str, relative: &str) -> Result<ParsedUrl> {
        self.deref().join_url(base_href, relative)
    }
    fn escape_component(&self, s: &str) -> String {
        self.deref().escape_component(s)
    }
    fn unescape_component(&self, s: &str) -> Result<String> {
        self.deref().unescape_component(s)
    }
    fn query_pairs(&self, url: &ParsedUrl) -> Vec<(String, String)> {
        self.deref().query_pairs(url)
    }
    fn with_query_pairs(
        &self,
        base: &ParsedUrl,
        pairs: &[(Cow<'_, str>, Cow<'_, str>)],
    ) -> Result<ParsedUrl> {
        self.deref().with_query_pairs(base, pairs)
    }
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

/// Replaces the query of a backend-normalized `href`, dropping the fragment.
///
/// `has_fragment` must reflect whether the URL carries a fragment (from the
/// [`ParsedUrl`] DTO): when there is none, `#` cannot appear elsewhere
/// because backends percent-encode it in path/query, so the `href` is used
/// as-is. Shared by backends without a native query setter (WinHTTP, WinRT)
/// so the splice logic is written once.
///
/// An empty query (`Some("")`) is treated like `None`: both remove the `?`.
#[doc(hidden)]
pub fn splice_href_query(href: &str, has_fragment: bool, query: Option<&str>) -> String {
    // `href` is backend-normalized, so `?`/`#` delimiters (if any) appear in
    // order.
    let without_fragment = if has_fragment {
        match href.find('#') {
            Some(idx) => &href[..idx],
            None => href,
        }
    } else {
        href
    };
    let base = match without_fragment.find('?') {
        Some(idx) => &without_fragment[..idx],
        None => without_fragment,
    };
    match query {
        None | Some("") => base.to_string(),
        Some(q) => {
            let mut out = String::with_capacity(base.len() + 1 + q.len());
            out.push_str(base);
            out.push('?');
            out.push_str(q);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_splice_href_query() {
        assert_eq!(
            splice_href_query("http://a/b?x=1#frag", true, None),
            "http://a/b"
        );
        assert_eq!(
            splice_href_query("http://a/b?x=1", false, Some("y=2")),
            "http://a/b?y=2"
        );
        assert_eq!(splice_href_query("http://a/b", false, None), "http://a/b");
        assert_eq!(
            splice_href_query("http://a/b", false, Some("")),
            "http://a/b"
        );
    }
}
