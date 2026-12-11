//! Platform-backed URL handling.
//!
//! [`Url`] is a non-generic owned wrapper around the backend-provided
//! [`ParsedUrl`](nyquest_interface::url::ParsedUrl) DTO. Backends are
//! stateless: each parse/join call returns owned data, and the facade owns
//! the returned [`ParsedUrl`] and exposes it through user-facing helpers.
//! Query manipulation is delegated to the backend so platform-native query
//! APIs are used where available.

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

fn global_backend_query_pairs(url: &ParsedUrl) -> Vec<(String, String)> {
    BACKEND
        .get()
        .expect("No backend registered. Please find a backend crate (e.g. nyquest-preset) and call the `register` method at program startup.")
        .query_pairs(url)
}

fn global_backend_with_query_pairs(
    base: &ParsedUrl,
    pairs: &[(&str, &str)],
) -> crate::Result<ParsedUrl> {
    BACKEND
        .get()
        .expect("No backend registered. Please find a backend crate (e.g. nyquest-preset) and call the `register` method at program startup.")
        .with_query_pairs(base, pairs)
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
    /// Decoding follows `application/x-www-form-urlencoded`: `+` means
    /// space and `%XX` is percent-decoded.
    ///
    /// # Platform differences
    ///
    /// Backends keep their native decoders as-is, so one backend differs:
    /// - NSURLSession follows RFC 3986 instead: a literal `+` stays `+`
    ///   and does **not** mean space.
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn query_pairs(&self) -> Vec<(String, String)> {
        global_backend_query_pairs(&self.inner)
    }

    /// Parses the query into decoded pairs using a custom backend value.
    ///
    /// The same platform differences as [`Url::query_pairs`] apply,
    /// depending on which backend value is passed.
    pub fn query_pairs_with(&self, backend: &impl AnyUrlBackend) -> Vec<(String, String)> {
        backend.query_pairs(&self.inner)
    }

    /// Returns a copy of this URL with its query replaced by `pairs`.
    ///
    /// An empty `pairs` slice removes the query. The fragment is dropped.
    /// Encoding follows `application/x-www-form-urlencoded` (space becomes
    /// `+`).
    ///
    /// # Platform differences
    ///
    /// Backends keep their native encoders as-is, so the exact bytes differ
    /// per backend:
    /// - curl (`curl_easy_escape`) and WinRT (`Uri.EscapeComponent`) follow
    ///   RFC 3986 for `*`/`~`: `*` becomes `%2A` (form keeps `*`), and `~`
    ///   stays unescaped (form requires `%7E`).
    /// - NSURLSession (`NSURLQueryItem`) follows RFC 3986 for `+`/space:
    ///   `+` stays literal (form requires `%2B`), and space becomes `%20`
    ///   (form requires `+`).
    ///
    /// Values still round-trip through [`Url::query_pairs`] on the same
    /// backend; only cross-backend byte equality of `query()` is affected.
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn with_query_pairs(&self, pairs: &[(&str, &str)]) -> crate::Result<Self> {
        Ok(Self {
            inner: global_backend_with_query_pairs(&self.inner, pairs)?,
        })
    }

    /// Returns a copy of this URL with its query replaced by `pairs`,
    /// resolved with a custom backend value.
    ///
    /// The same platform differences as [`Url::with_query_pairs`] apply,
    /// depending on which backend value is passed.
    pub fn with_query_pairs_with(
        &self,
        backend: &impl AnyUrlBackend,
        pairs: &[(&str, &str)],
    ) -> crate::Result<Self> {
        Ok(Self {
            inner: backend
                .with_query_pairs(&self.inner, pairs)
                .map_err(crate::Error::from)?,
        })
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
