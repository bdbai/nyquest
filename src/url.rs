//! Platform-backed URL handling.
//!
//! [`Url`] is a generic owned wrapper around the backend-provided
//! [`ParsedUrl`](nyquest_interface::url::ParsedUrl) DTO. The single type
//! parameter `B` is the stored backend handle, defaulting to
//! [`GlobalBackend`](crate::GlobalBackend), which resolves to the globally
//! registered backend on each use. Custom backends are held the same way
//! [`crate::ClientBuilder::custom_backend`] holds them: typically by reference
//! (e.g. `&MyBackend`), or by a smart pointer such as `Box`/`Arc`.
//!
//! Handles work through [`AnyUrlBackend`](nyquest_interface::url::AnyUrlBackend):
//! it is blanket-implemented for every `T: Deref` whose target implements it
//! (with `?Sized` targets supported, so `Box<dyn AnyUrlBackend>` works too),
//! and [`GlobalBackend`](crate::GlobalBackend) implements it by resolving the
//! global backend on each call.
//!
//! Backends are stateless: each parse/join call returns owned data, and the
//! facade owns the returned [`ParsedUrl`] and exposes it through user-facing
//! helpers. Query manipulation is delegated to the stored backend so
//! platform-native query APIs are used where available.

use std::borrow::Cow;
use std::fmt;

use nyquest_interface::register::BACKEND;
use nyquest_interface::url::{AnyUrlBackend, ParsedUrl};

use crate::GlobalBackend;

/// A parsed URL backed by a URL-capable backend.
///
/// The default `Url` (i.e. `Url<GlobalBackend>`) uses the globally registered
/// backend, resolved on each call.
///
/// # Basic usage
///
/// Register a backend first (e.g. call `nyquest_preset::register()` at
/// program startup), then start from [`Url::parse`]:
///
/// ```rust,no_run
/// use nyquest::{Url, url_query};
///
/// # fn main() -> nyquest::Result<()> {
/// let url = Url::parse("https://example.com:8080/path?foo=bar#frag")?;
/// assert_eq!(url.scheme(), "https");
/// assert_eq!(url.host(), "example.com");
/// assert_eq!(url.port(), Some(8080));
/// assert_eq!(url.path(), "/path");
/// assert_eq!(url.query(), Some("foo=bar"));
/// assert_eq!(url.fragment(), Some("frag"));
/// assert_eq!(url.as_str(), "https://example.com:8080/path?foo=bar#frag");
///
/// // Inspect decoded query pairs, or build a new URL from them:
/// let pairs = url.query_pairs();
/// assert_eq!(pairs, [("foo".to_string(), "bar".to_string())]);
/// // Note: `with_query_pairs` replaces the query and drops the fragment.
/// let copied = url.with_query_pairs([("foo", "baz")])?;
/// assert_eq!(copied.as_str(), "https://example.com:8080/path?foo=baz");
///
/// // Use `url_query!` for mixed key/value types (e.g. `&str` next to `String`),
/// // which a plain array literal cannot express without manual `Cow` unification:
/// let page = 2;
/// let filtered = url.with_query_pairs(url_query! {
///     "foo" => "baz",
///     "page" => page.to_string(),
/// })?;
/// assert_eq!(filtered.as_str(), "https://example.com:8080/path?foo=baz&page=2");
///
/// // Resolve a relative reference against this URL (RFC 3986):
/// let joined = url.join("../other")?;
/// println!("{joined}");
/// # Ok(())
/// # }
/// ```
///
/// # Custom backends
///
/// Use [`Url::parse_with_backend`] to parse
/// with a custom backend value instead; the returned value stores that handle
/// and reuses it for subsequent [`Url::join`]/query operations, mirroring
/// [`ClientBuilder::custom_backend`](crate::ClientBuilder::custom_backend).
/// [`Url::use_backend`] swaps the stored handle while keeping the parsed
/// data, including switching back to the global backend with
/// [`GlobalBackend`](crate::GlobalBackend).
///
/// The type parameter `B` is the stored backend handle (defaults to
/// [`GlobalBackend`](crate::GlobalBackend)). Any `B: AnyUrlBackend` works:
/// thanks to the blanket [`Deref`](std::ops::Deref) forwarding impl on
/// [`AnyUrlBackend`](nyquest_interface::url::AnyUrlBackend), reference-like
/// handles such as `&T`, `Box<T>` or `Arc<T>` (and trait objects like
/// `Box<dyn AnyUrlBackend>`) implement it automatically, so callers normally
/// don't annotate `B`. Instance operations that return a new `Url` require
/// `B: Clone` to carry the handle over.
///
/// The inner representation is plain owned strings plus the handle, so a
/// `Url` with a reference handle (or the zero-sized [`GlobalBackend`]) is
/// cheap to clone and safe to share across threads for `Send + Sync`
/// backends. Formatting never touches native handles:
/// [`Display`](std::fmt::Display) writes the normalized `href`.
///
/// Equality compares the parsed URL value only; the stored backend handle is
/// ignored.
#[derive(Clone)]
pub struct Url<B = GlobalBackend> {
    inner: ParsedUrl,
    backend: B,
}

impl<B> PartialEq for Url<B> {
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

impl<B> Eq for Url<B> {}

fn known_default_port(scheme: &str) -> Option<u16> {
    nyquest_interface::url::known_default_port(scheme)
}

fn reject_nul(s: &str) -> crate::Result<()> {
    if s.contains('\0') {
        return Err(crate::Error::InvalidUrl);
    }
    Ok(())
}

/// Conversion of one query pair into owned-or-borrowed strings.
///
/// This is the per-item bound behind [`Url::with_query_pairs`]: each item the
/// caller iterates must convert into a `(Cow, Cow)` pair without forcing a
/// particular container. Two impls cover every container shape with zero
/// key/value-byte clones:
///
/// - owned `(K, V)` with `K/V: Into<Cow<'a, str>>` — moved in (`String` becomes
///   `Cow::Owned` by move, `&'a str`/`Cow<'a>` become `Cow::Borrowed`);
/// - borrowed `&(K, V)` with `K/V: AsRef<str>` — re-borrowed as
///   `Cow::Borrowed` views into caller-held (or facade-moved) storage.
///
/// So `Vec<(String, String)>` by value, `&Vec<...>`, `&[...]`, arrays by
/// value or by reference, and lazy iterators like
/// `(0..n).map(|i| (format!(...), ...))` all work; the facade collects the
/// resulting small `Vec<(Cow, Cow)>` and hands `&[...]` to the backend.
pub trait IntoQueryPair<'a> {
    /// Converts one query pair into owned-or-borrowed strings.
    fn into_query_pair(self) -> (Cow<'a, str>, Cow<'a, str>);
}

impl<'a, K, V> IntoQueryPair<'a> for (K, V)
where
    K: Into<Cow<'a, str>>,
    V: Into<Cow<'a, str>>,
{
    fn into_query_pair(self) -> (Cow<'a, str>, Cow<'a, str>) {
        (self.0.into(), self.1.into())
    }
}

impl<'a, 'b, K, V> IntoQueryPair<'a> for &'b (K, V)
where
    K: AsRef<str>,
    V: AsRef<str>,
    'b: 'a,
{
    fn into_query_pair(self) -> (Cow<'a, str>, Cow<'a, str>) {
        (
            Cow::Borrowed(self.0.as_ref()),
            Cow::Borrowed(self.1.as_ref()),
        )
    }
}

impl<B> Url<B> {
    /// Swaps the backend handle used for subsequent operations on this value.
    ///
    /// The parsed data is kept as-is; only the handle used by [`Url::join`],
    /// [`Url::query_pairs`], [`Url::with_query_pairs`] and
    /// [`Url::without_query`] changes. The new handle can be any
    /// [`AnyUrlBackend`](nyquest_interface::url::AnyUrlBackend) value, so
    /// `url.use_backend(&other)` just works, as does switching back to the
    /// global backend with [`GlobalBackend`](crate::GlobalBackend):
    ///
    /// ```
    /// # use std::borrow::Cow;
    /// # use nyquest::{GlobalBackend, Url};
    /// # use nyquest_interface::url::{AnyUrlBackend, ParsedUrl};
    /// # #[derive(Debug, Clone, Default)]
    /// # struct DocBackend;
    /// # impl AnyUrlBackend for DocBackend {
    /// #     fn parse_url(&self, s: &str) -> nyquest_interface::Result<ParsedUrl> {
    /// #         Ok(ParsedUrl { href: s.into(), scheme: "https".into(), username: None, password: None, host: "example.com".into(), port: None, path: "/".into(), query: None, fragment: None })
    /// #     }
    /// #     fn join_url(&self, base_href: &str, relative: &str) -> nyquest_interface::Result<ParsedUrl> {
    /// #         self.parse_url(&format!("{base_href}{relative}"))
    /// #     }
    /// #     fn escape_component(&self, s: &str) -> String { s.into() }
    /// #     fn unescape_component(&self, s: &str) -> nyquest_interface::Result<String> { Ok(s.into()) }
    /// #     fn query_pairs(&self, _url: &ParsedUrl) -> Vec<(String, String)> { Vec::new() }
    /// #     fn with_query_pairs(&self, base: &ParsedUrl, _pairs: &[(Cow<'_, str>, Cow<'_, str>)]) -> nyquest_interface::Result<ParsedUrl> { Ok(base.clone()) }
    /// # }
    /// # fn main() -> nyquest::Result<()> {
    /// let backend = DocBackend;
    /// let url = Url::parse_with_backend(&backend, "https://example.com/")?;
    /// let custom = url.use_backend(&backend);
    /// let joined = custom.join("path")?;
    /// assert_eq!(joined.as_str(), "https://example.com/path");
    /// let _global = joined.use_backend(GlobalBackend);
    /// # Ok(())
    /// # }
    /// ```
    pub fn use_backend<C>(self, backend: C) -> Url<C> {
        Url {
            inner: self.inner,
            backend,
        }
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
}

impl GlobalBackend {
    fn get_as_url() -> &'static dyn AnyUrlBackend {
        BACKEND
            .get()
            .expect("No backend registered. Please find a backend crate (e.g. nyquest-preset) and call the `register` method at program startup.")
            .as_ref()
    }
}

impl AnyUrlBackend for GlobalBackend {
    fn parse_url(&self, s: &str) -> nyquest_interface::Result<ParsedUrl> {
        Self::get_as_url().parse_url(s)
    }
    fn join_url(&self, base_href: &str, relative: &str) -> nyquest_interface::Result<ParsedUrl> {
        Self::get_as_url().join_url(base_href, relative)
    }
    fn escape_component(&self, s: &str) -> String {
        Self::get_as_url().escape_component(s)
    }
    fn unescape_component(&self, s: &str) -> nyquest_interface::Result<String> {
        Self::get_as_url().unescape_component(s)
    }
    fn query_pairs(&self, url: &ParsedUrl) -> Vec<(String, String)> {
        Self::get_as_url().query_pairs(url)
    }
    fn with_query_pairs(
        &self,
        base: &ParsedUrl,
        pairs: &[(Cow<'_, str>, Cow<'_, str>)],
    ) -> nyquest_interface::Result<ParsedUrl> {
        Self::get_as_url().with_query_pairs(base, pairs)
    }
}

impl Url {
    /// Parses `s` as an absolute URL using the globally registered backend.
    ///
    /// This is the constructor for the default `Url`
    /// (`Url<GlobalBackend>`). For a custom backend
    /// value, use [`Url::parse_with_backend`].
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn parse(s: impl AsRef<str>) -> crate::Result<Self> {
        Self::parse_with_backend(GlobalBackend, s)
    }

    /// Percent-encodes a single URL component using the global backend.
    ///
    /// For a custom backend value, use [`Url::escape_with_backend`].
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered when using the global backend.
    pub fn escape(s: impl AsRef<str>) -> String {
        Self::escape_with_backend(GlobalBackend, s)
    }

    /// Reverses [`Url::escape`] using the global backend.
    ///
    /// For a custom backend value, use [`Url::unescape_with_backend`].
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered when using the global backend.
    pub fn unescape(s: impl AsRef<str>) -> crate::Result<String> {
        Self::unescape_with_backend(GlobalBackend, s)
    }
}

impl<B: AnyUrlBackend> Url<B> {
    /// Parses `s` as an absolute URL with the given backend handle.
    ///
    /// This mirrors [`crate::ClientBuilder::custom_backend`]: no global
    /// state is touched, and the handle is stored in the returned `Url` for
    /// subsequent [`Url::join`]/query operations:
    ///
    /// ```
    /// # use std::borrow::Cow;
    /// # use nyquest::Url;
    /// # use nyquest_interface::url::{AnyUrlBackend, ParsedUrl};
    /// # #[derive(Debug, Clone, Default)]
    /// # struct DocBackend;
    /// # impl AnyUrlBackend for DocBackend {
    /// #     fn parse_url(&self, s: &str) -> nyquest_interface::Result<ParsedUrl> {
    /// #         Ok(ParsedUrl { href: s.into(), scheme: "https".into(), username: None, password: None, host: "example.com".into(), port: None, path: "/".into(), query: None, fragment: None })
    /// #     }
    /// #     fn join_url(&self, base_href: &str, relative: &str) -> nyquest_interface::Result<ParsedUrl> {
    /// #         self.parse_url(&format!("{base_href}{relative}"))
    /// #     }
    /// #     fn escape_component(&self, s: &str) -> String { s.into() }
    /// #     fn unescape_component(&self, s: &str) -> nyquest_interface::Result<String> { Ok(s.into()) }
    /// #     fn query_pairs(&self, _url: &ParsedUrl) -> Vec<(String, String)> { Vec::new() }
    /// #     fn with_query_pairs(&self, base: &ParsedUrl, _pairs: &[(Cow<'_, str>, Cow<'_, str>)]) -> nyquest_interface::Result<ParsedUrl> { Ok(base.clone()) }
    /// # }
    /// # fn main() -> nyquest::Result<()> {
    /// let backend = DocBackend;
    /// let url = Url::parse_with_backend(&backend, "https://example.com/")?;
    /// let joined = url.join("path")?;
    /// assert_eq!(joined.as_str(), "https://example.com/path");
    /// # Ok(())
    /// # }
    /// ```
    pub fn parse_with_backend(backend: B, s: impl AsRef<str>) -> crate::Result<Self> {
        let s = s.as_ref();
        reject_nul(s)?;
        let inner = backend.parse_url(s).map_err(crate::Error::from)?;
        Ok(Self { inner, backend })
    }

    /// Percent-encodes a single URL component with the given backend handle.
    pub fn escape_with_backend(backend: B, s: impl AsRef<str>) -> String {
        backend.escape_component(s.as_ref())
    }

    /// Reverses [`Url::escape_with_backend`] with the given backend handle.
    pub fn unescape_with_backend(backend: B, s: impl AsRef<str>) -> crate::Result<String> {
        backend
            .unescape_component(s.as_ref())
            .map_err(crate::Error::from)
    }

    /// Parses the query into decoded `(name, value)` pairs with the stored backend.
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
    /// Panics if the stored handle is the global backend and no backend is registered.
    pub fn query_pairs(&self) -> Vec<(String, String)> {
        self.backend.query_pairs(&self.inner)
    }
}

impl<B: AnyUrlBackend + Clone> Url<B> {
    /// Resolves `relative` against this URL with the stored backend handle.
    ///
    /// When `relative` is absolute, it replaces the base (RFC 3986). The
    /// handle stored at construction ([`Url::parse`],
    /// [`Url::parse_with_backend`]) or set by [`Url::use_backend`] is
    /// cloned into the returned value.
    pub fn join(&self, relative: impl AsRef<str>) -> crate::Result<Self> {
        let relative = relative.as_ref();
        reject_nul(relative)?;
        Ok(Self {
            inner: self
                .backend
                .join_url(&self.inner.href, relative)
                .map_err(crate::Error::from)?,
            backend: self.backend.clone(),
        })
    }

    /// Returns a copy of this URL with its query replaced by `pairs`, using the stored backend.
    ///
    /// Each iterated item converts into a `(Cow, Cow)` pair (see
    /// [`IntoQueryPair`]): owned `(K, V)` pairs with `K/V: Into<Cow>` are
    /// moved in without cloning string bytes, and `&(K, V)` references with
    /// `K/V: AsRef<str>` are re-borrowed as `Cow::Borrowed` views. That
    /// covers borrowed or owned slices, `Vec`s, arrays, and lazy iterators.
    /// Containers still require one uniform element type, so for mixed
    /// types per pair (e.g. a `"lit"` key next to a `String` value in
    /// another pair) use [`crate::url_query`]:
    ///
    /// ```
    /// # use std::borrow::Cow;
    /// # use nyquest::{Url, url_query};
    /// # use nyquest_interface::url::{AnyUrlBackend, ParsedUrl};
    /// # #[derive(Debug, Clone, Default)]
    /// # struct DocBackend;
    /// # impl AnyUrlBackend for DocBackend {
    /// #     fn parse_url(&self, s: &str) -> nyquest_interface::Result<ParsedUrl> {
    /// #         let query = s.split_once('?').map(|(_, q)| q.to_string());
    /// #         Ok(ParsedUrl { href: s.into(), scheme: "https".into(), username: None, password: None, host: "example.com".into(), port: None, path: "/".into(), query, fragment: None })
    /// #     }
    /// #     fn join_url(&self, base_href: &str, relative: &str) -> nyquest_interface::Result<ParsedUrl> {
    /// #         self.parse_url(&format!("{base_href}{relative}"))
    /// #     }
    /// #     fn escape_component(&self, s: &str) -> String { s.into() }
    /// #     fn unescape_component(&self, s: &str) -> nyquest_interface::Result<String> { Ok(s.into()) }
    /// #     fn query_pairs(&self, url: &ParsedUrl) -> Vec<(String, String)> {
    /// #         url.query.as_deref().unwrap_or("").split('&').filter(|s| !s.is_empty()).filter_map(|kv| kv.split_once('=').map(|(k, v)| (k.into(), v.into()))).collect()
    /// #     }
    /// #     fn with_query_pairs(&self, base: &ParsedUrl, pairs: &[(Cow<'_, str>, Cow<'_, str>)]) -> nyquest_interface::Result<ParsedUrl> {
    /// #         let base_href = base.href.split(['?', '#']).next().unwrap_or(&base.href);
    /// #         let query = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    /// #         let href = if query.is_empty() { base_href.into() } else { format!("{base_href}?{query}") };
    /// #         Ok(ParsedUrl { href, query: if query.is_empty() { None } else { Some(query) }, fragment: None, ..base.clone() })
    /// #     }
    /// # }
    /// # fn main() -> nyquest::Result<()> {
    /// # let backend = DocBackend;
    /// # let url = Url::parse_with_backend(&backend, "https://example.com/")?;
    /// assert_eq!(
    ///     url.with_query_pairs(&[("a", "1")])?.as_str(),
    ///     "https://example.com/?a=1"
    /// );
    /// assert_eq!(
    ///     url.with_query_pairs(vec![("a".to_string(), "1".to_string())])?.as_str(),
    ///     "https://example.com/?a=1"
    /// );
    /// assert_eq!(
    ///     url.with_query_pairs(vec![(String::from("k"), Cow::Borrowed("v"))])?.as_str(),
    ///     "https://example.com/?k=v"
    /// );
    /// assert_eq!(
    ///     url.with_query_pairs((0..2).map(|i| (format!("k{i}"), format!("v{i}"))))?.as_str(),
    ///     "https://example.com/?k0=v0&k1=v1"
    /// );
    /// assert_eq!(
    ///     url.with_query_pairs(url_query! {"a" => "1", "b" => 2.to_string()})?.as_str(),
    ///     "https://example.com/?a=1&b=2"
    /// );
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// An empty input removes the query, but an empty literal needs a type
    /// annotation; prefer [`Url::without_query`] for that case. The fragment
    /// is dropped.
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
    /// The stored backend handle is cloned into the returned value.
    ///
    /// # Panics
    ///
    /// Panics if the stored handle is the global backend and no backend is registered.
    pub fn with_query_pairs<'a, I, J>(&self, pairs: I) -> crate::Result<Self>
    where
        I: IntoIterator<Item = J>,
        J: IntoQueryPair<'a>,
    {
        let owned: Vec<_> = pairs
            .into_iter()
            .map(IntoQueryPair::into_query_pair)
            .collect();
        Ok(Self {
            inner: self
                .backend
                .with_query_pairs(&self.inner, &owned)
                .map_err(crate::Error::from)?,
            backend: self.backend.clone(),
        })
    }

    /// Returns a copy of this URL with its query removed, using the stored backend.
    ///
    /// This is equivalent to `with_query_pairs` with an empty slice, but
    /// avoids the type annotation an empty slice would require
    /// (e.g. `&[] as &[(&str, &str)]`).
    /// The fragment is dropped. The stored backend handle is cloned into
    /// the returned value.
    ///
    /// # Panics
    ///
    /// Panics if the stored handle is the global backend and no backend is registered.
    #[inline]
    pub fn without_query(&self) -> crate::Result<Self> {
        Ok(Self {
            inner: self.backend.with_query_pairs(&self.inner, &[])?,
            backend: self.backend.clone(),
        })
    }
}

impl<B> fmt::Display for Url<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.href.fmt(f)
    }
}

impl<B> fmt::Debug for Url<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Url({:?})", self.inner.href)
    }
}

/// Constructs a query-pair array from heterogeneous key/value types.
///
/// Each key and value can be any type that implements
/// `Into<Cow<'_, str>>` (`&str`, `String`, `Cow<str>`, ...), and each pair
/// may use different types. This fills the gap generics cannot: a
/// `Vec` or array literal requires one uniform element type, so
/// `vec![("a", "1"), ("b", owned_string)]` does not compile without
/// manually unifying to `Cow`. The macro converts each side to `Cow`
/// before collecting, so mixed literals and owned strings just work:
///
/// ```
/// # use std::borrow::Cow;
/// # use nyquest::url_query;
/// let page = 2;
/// let pairs = url_query! {
///     "filter" => "all",
///     "page" => page.to_string(),
///     String::from("q") => Cow::Borrowed("x"),
/// };
/// assert_eq!(pairs.len(), 3);
/// ```
///
/// The result is a `[(Cow<'_, str>, Cow<'_, str>); N]` array ready for
/// [`Url::with_query_pairs`]. If a `Vec` is needed, collect it
/// (e.g. `url_query! { ... }.into_iter().collect::<Vec<_>>()`):
///
/// ```
/// # use std::borrow::Cow;
/// # use nyquest::{Url, url_query};
/// # use nyquest_interface::url::{AnyUrlBackend, ParsedUrl};
/// # #[derive(Debug, Clone, Default)]
/// # struct DocBackend;
/// # impl AnyUrlBackend for DocBackend {
/// #     fn parse_url(&self, s: &str) -> nyquest_interface::Result<ParsedUrl> {
/// #         let query = s.split_once('?').map(|(_, q)| q.to_string());
/// #         Ok(ParsedUrl { href: s.into(), scheme: "https".into(), username: None, password: None, host: "example.com".into(), port: None, path: "/".into(), query, fragment: None })
/// #     }
/// #     fn join_url(&self, base_href: &str, relative: &str) -> nyquest_interface::Result<ParsedUrl> {
/// #         self.parse_url(&format!("{base_href}{relative}"))
/// #     }
/// #     fn escape_component(&self, s: &str) -> String { s.into() }
/// #     fn unescape_component(&self, s: &str) -> nyquest_interface::Result<String> { Ok(s.into()) }
/// #     fn query_pairs(&self, url: &ParsedUrl) -> Vec<(String, String)> {
/// #         url.query.as_deref().unwrap_or("").split('&').filter(|s| !s.is_empty()).filter_map(|kv| kv.split_once('=').map(|(k, v)| (k.into(), v.into()))).collect()
/// #     }
/// #     fn with_query_pairs(&self, base: &ParsedUrl, pairs: &[(Cow<'_, str>, Cow<'_, str>)]) -> nyquest_interface::Result<ParsedUrl> {
/// #         let base_href = base.href.split(['?', '#']).next().unwrap_or(&base.href);
/// #         let query = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
/// #         let href = if query.is_empty() { base_href.into() } else { format!("{base_href}?{query}") };
/// #         Ok(ParsedUrl { href, query: if query.is_empty() { None } else { Some(query) }, fragment: None, ..base.clone() })
/// #     }
/// # }
/// # fn main() -> nyquest::Result<()> {
/// # let backend = DocBackend;
/// # let url = Url::parse_with_backend(&backend, "https://example.com/")?;
/// assert_eq!(
///     url.with_query_pairs(url_query! {"a" => "1"})?.as_str(),
///     "https://example.com/?a=1"
/// );
/// # Ok(())
/// # }
/// ```
///
/// An empty invocation yields an empty array (unlike a bare `&[]`, no type
/// annotation is needed), though [`Url::without_query`] is preferred for
/// that case.
#[macro_export]
macro_rules! url_query {
    ($($key:expr => $value:expr),* $(,)?) => {{
        let kvp: [(
            ::std::borrow::Cow<'_, str>,
            ::std::borrow::Cow<'_, str>,
        ); _] = [$((
            ::std::convert::Into::<::std::borrow::Cow<'_, str>>::into($key),
            ::std::convert::Into::<::std::borrow::Cow<'_, str>>::into($value),
        ),)*];
        kvp
    }};
}
