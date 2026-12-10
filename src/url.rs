//! Platform-backed URL handling.
//!
//! [`Url`] is a non-generic owned wrapper around the backend-provided
//! [`ParsedUrl`](nyquest_interface::url::ParsedUrl) DTO. Backends stay
//! stateless: each parse/join call returns owned data, and the facade owns
//! caching, port normalization helpers, query building, and formatting.

use std::fmt;

use nyquest_interface::register::BACKEND;
use nyquest_interface::url::{AnyUrlBackend, ParsedUrl};

/// A parsed URL backed by the registered platform backend.
///
/// The inner representation is plain owned strings, so `Url` is cheap to
/// clone and safe to share across threads. Formatting never touches native
/// handles: [`Display`](std::fmt::Display) writes the normalized `href`.
#[derive(Clone, PartialEq, Eq)]
pub struct Url {
    inner: ParsedUrl,
}

fn known_default_port(scheme: &str) -> Option<u16> {
    nyquest_interface::url::known_default_port(scheme)
}

fn global_backend_parse(s: &str) -> crate::Result<ParsedUrl> {
    BACKEND
        .get()
        .expect("No backend registered. Please find a backend crate (e.g. nyquest-preset) and call the `register` method at program startup.")
        .parse_url(s)
        .map_err(crate::Error::from)
}

fn global_backend_join(base_href: &str, relative: &str) -> crate::Result<ParsedUrl> {
    BACKEND
        .get()
        .expect("No backend registered. Please find a backend crate (e.g. nyquest-preset) and call the `register` method at program startup.")
        .join_url(base_href, relative)
        .map_err(crate::Error::from)
}

fn global_backend_escape(s: &str) -> String {
    BACKEND
        .get()
        .expect("No backend registered. Please find a backend crate (e.g. nyquest-preset) and call the `register` method at program startup.")
        .escape_component(s)
}

fn global_backend_unescape(s: &str) -> crate::Result<String> {
    BACKEND
        .get()
        .expect("No backend registered. Please find a backend crate (e.g. nyquest-preset) and call the `register` method at program startup.")
        .unescape_component(s)
        .map_err(crate::Error::from)
}

fn reject_nul(s: &str) -> crate::Result<()> {
    if s.contains('\0') {
        return Err(crate::Error::InvalidUrl);
    }
    Ok(())
}

impl Url {
    /// Parses `s` as an absolute URL using the globally registered backend.
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn parse(s: &str) -> crate::Result<Self> {
        reject_nul(s)?;
        Ok(Self {
            inner: global_backend_parse(s)?,
        })
    }

    /// Parses `s` as an absolute URL using a custom backend value.
    ///
    /// This mirrors [`crate::ClientBuilder::custom_backend`]: the backend
    /// value is used only for this call and no global state is touched.
    pub fn parse_with(backend: &impl AnyUrlBackend, s: &str) -> crate::Result<Self> {
        reject_nul(s)?;
        Ok(Self {
            inner: backend.parse_url(s).map_err(crate::Error::from)?,
        })
    }

    /// Resolves `relative` against this URL using the globally registered backend.
    ///
    /// When `relative` is absolute, it replaces the base (RFC 3986).
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn join(&self, relative: &str) -> crate::Result<Self> {
        reject_nul(relative)?;
        Ok(Self {
            inner: global_backend_join(&self.inner.href, relative)?,
        })
    }

    /// Resolves `relative` against this URL using a custom backend value.
    pub fn join_with(&self, backend: &impl AnyUrlBackend, relative: &str) -> crate::Result<Self> {
        reject_nul(relative)?;
        Ok(Self {
            inner: backend
                .join_url(&self.inner.href, relative)
                .map_err(crate::Error::from)?,
        })
    }

    /// Returns the normalized serialization of this URL.
    pub fn href(&self) -> &str {
        &self.inner.href
    }

    /// Returns the normalized serialization of this URL.
    pub fn as_str(&self) -> &str {
        &self.inner.href
    }

    /// Returns the lowercased scheme without trailing `:`, e.g. `https`.
    pub fn scheme(&self) -> &str {
        &self.inner.scheme
    }

    /// Returns the username in userinfo, if present.
    pub fn username(&self) -> Option<&str> {
        self.inner.username.as_deref()
    }

    /// Returns the password in userinfo, if present.
    pub fn password(&self) -> Option<&str> {
        self.inner.password.as_deref()
    }

    /// Returns the host without port or brackets.
    pub fn host(&self) -> &str {
        &self.inner.host
    }

    /// Returns the explicit non-default port, if any.
    ///
    /// `None` means the port was missing or equaled the well-known default
    /// for the scheme. Use [`Url::port_or_known_default`] for dialing.
    pub fn port(&self) -> Option<u16> {
        self.inner.port
    }

    /// Returns the effective port, falling back to the well-known default.
    pub fn port_or_known_default(&self) -> Option<u16> {
        self.inner
            .port
            .or_else(|| known_default_port(&self.inner.scheme))
    }

    /// Returns `true` when the URL carries no explicit port or the explicit
    /// port equals the well-known default for the scheme.
    pub fn is_default_port(&self) -> bool {
        self.inner.port.is_none()
    }

    /// Returns the path component (may be empty when the backend has no path notion).
    pub fn path(&self) -> &str {
        &self.inner.path
    }

    /// Returns the query without leading `?`, if present.
    pub fn query(&self) -> Option<&str> {
        self.inner.query.as_deref()
    }

    /// Returns the fragment without leading `#`, if present.
    pub fn fragment(&self) -> Option<&str> {
        self.inner.fragment.as_deref()
    }

    /// Parses the query into decoded `(name, value)` pairs.
    ///
    /// Implemented once in the facade over [`Url::query`] so all backends
    /// share the same `+`/`%20` semantics.
    pub fn query_pairs(&self) -> Vec<(String, String)> {
        parse_query_pairs(self.inner.query.as_deref())
    }

    /// Returns a copy of this URL with its query replaced by `pairs`.
    ///
    /// An empty `pairs` slice removes the query. Encoding follows
    /// `application/x-www-form-urlencoded` (space becomes `+`).
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn with_query_pairs(&self, pairs: &[(&str, &str)]) -> crate::Result<Self> {
        let query = build_query_pairs(pairs);
        self.with_query(query.as_deref())
    }

    /// Returns a copy of this URL with its query replaced by `pairs`,
    /// resolved with a custom backend value.
    pub fn with_query_pairs_with(
        &self,
        backend: &impl AnyUrlBackend,
        pairs: &[(&str, &str)],
    ) -> crate::Result<Self> {
        let query = build_query_pairs(pairs);
        self.with_query_with(backend, query.as_deref())
    }

    fn with_query(&self, query: Option<&str>) -> crate::Result<Self> {
        let base = strip_query_fragment(&self.inner.href, self.inner.fragment.is_some());
        let href = splice_query(base, query);
        Self::parse(&href)
    }

    fn with_query_with(
        &self,
        backend: &impl AnyUrlBackend,
        query: Option<&str>,
    ) -> crate::Result<Self> {
        let base = strip_query_fragment(&self.inner.href, self.inner.fragment.is_some());
        let href = splice_query(base, query);
        Self::parse_with(backend, &href)
    }

    /// Percent-encodes a single URL component using the global backend.
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn escape(s: &str) -> String {
        global_backend_escape(s)
    }

    /// Percent-encodes a single URL component using a custom backend value.
    pub fn escape_with(backend: &impl AnyUrlBackend, s: &str) -> String {
        backend.escape_component(s)
    }

    /// Reverses [`Url::escape`] using the global backend.
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn unescape(s: &str) -> crate::Result<String> {
        global_backend_unescape(s)
    }

    /// Reverses [`Url::escape_with`] using a custom backend value.
    pub fn unescape_with(backend: &impl AnyUrlBackend, s: &str) -> crate::Result<String> {
        backend.unescape_component(s).map_err(crate::Error::from)
    }
}

fn parse_query_pairs(query: Option<&str>) -> Vec<(String, String)> {
    let Some(query) = query else {
        return Vec::new();
    };
    form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect()
}

fn build_query_pairs(pairs: &[(&str, &str)]) -> Option<String> {
    if pairs.is_empty() {
        return None;
    }
    let mut ser = form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        ser.append_pair(k, v);
    }
    Some(ser.finish())
}

fn strip_query_fragment(href: &str, has_fragment: bool) -> &str {
    // `href` is backend-normalized, so `?`/`#` delimiters (if any) appear in
    // order. Fragment presence is known from the DTO; when there is no
    // fragment, `#` cannot appear (backends percent-encode it in path/query).
    let without_fragment = if has_fragment {
        match href.find('#') {
            Some(idx) => &href[..idx],
            None => href,
        }
    } else {
        href
    };
    if let Some(idx) = without_fragment.find('?') {
        &without_fragment[..idx]
    } else {
        without_fragment
    }
}

fn splice_query(base: &str, query: Option<&str>) -> String {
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

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.href.fmt(f)
    }
}

impl fmt::Debug for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Url({:?})", self.inner.href)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_query_helpers() {
        assert!(parse_query_pairs(None).is_empty());
        assert!(parse_query_pairs(Some("")).is_empty());
        let pairs = parse_query_pairs(Some("a=1&b=hello+world&c=%26%3D"));
        assert_eq!(
            pairs,
            vec![
                ("a".to_string(), "1".to_string()),
                ("b".to_string(), "hello world".to_string()),
                ("c".to_string(), "&=".to_string()),
            ]
        );
        assert_eq!(build_query_pairs(&[]), None);
        let q = build_query_pairs(&[("a", "1"), ("b", "hello world")]).unwrap();
        assert_eq!(q, "a=1&b=hello+world");
        assert_eq!(
            strip_query_fragment("http://a/b?x=1#frag", true),
            "http://a/b"
        );
        assert_eq!(strip_query_fragment("http://a/b?x=1", false), "http://a/b");
        assert_eq!(splice_query("http://a/b", None), "http://a/b");
        assert_eq!(splice_query("http://a/b", Some("x=1")), "http://a/b?x=1");
    }
}
