//! Platform-backed URL handling.
//!
//! [`Url`] is a non-generic owned wrapper around the backend-provided
//! [`ParsedUrl`](nyquest_interface::url::ParsedUrl) DTO. Backends are
//! stateless: each parse/join call returns owned data, and the facade owns
//! the returned [`ParsedUrl`] and exposes it through user-facing helpers.
//! Query manipulation is delegated to the backend so platform-native query
//! APIs are used where available.

use std::borrow::Cow;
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
    pairs: &[(Cow<'_, str>, Cow<'_, str>)],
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

impl Url {
    /// Parses `s` as an absolute URL using the globally registered backend.
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn parse(s: impl AsRef<str>) -> crate::Result<Self> {
        let s = s.as_ref();
        reject_nul(s)?;
        Ok(Self {
            inner: global_backend_parse(s)?,
        })
    }

    /// Parses `s` as an absolute URL using a custom backend value.
    ///
    /// This mirrors [`crate::ClientBuilder::custom_backend`]: the backend
    /// value is used only for this call and no global state is touched.
    pub fn parse_with(backend: &impl AnyUrlBackend, s: impl AsRef<str>) -> crate::Result<Self> {
        let s = s.as_ref();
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
    pub fn join(&self, relative: impl AsRef<str>) -> crate::Result<Self> {
        let relative = relative.as_ref();
        reject_nul(relative)?;
        Ok(Self {
            inner: global_backend_join(&self.inner.href, relative)?,
        })
    }

    /// Resolves `relative` against this URL using a custom backend value.
    pub fn join_with(
        &self,
        backend: &impl AnyUrlBackend,
        relative: impl AsRef<str>,
    ) -> crate::Result<Self> {
        let relative = relative.as_ref();
        reject_nul(relative)?;
        Ok(Self {
            inner: backend
                .join_url(&self.inner.href, relative)
                .map_err(crate::Error::from)?,
        })
    }

    /// Returns the normalized serialization of this URL.
    #[inline]
    pub fn href(&self) -> &str {
        &self.inner.href
    }

    /// Returns the normalized serialization of this URL.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.inner.href
    }

    /// Returns the lowercased scheme without trailing `:`, e.g. `https`.
    #[inline]
    pub fn scheme(&self) -> &str {
        &self.inner.scheme
    }

    /// Returns the username in userinfo, if present.
    #[inline]
    pub fn username(&self) -> Option<&str> {
        self.inner.username.as_deref()
    }

    /// Returns the password in userinfo, if present.
    #[inline]
    pub fn password(&self) -> Option<&str> {
        self.inner.password.as_deref()
    }

    /// Returns the host without port or brackets.
    #[inline]
    pub fn host(&self) -> &str {
        &self.inner.host
    }

    /// Returns the explicit non-default port, if any.
    ///
    /// `None` means the port was missing or equaled the well-known default
    /// for the scheme. Use [`Url::port_or_known_default`] for dialing.
    #[inline]
    pub fn port(&self) -> Option<u16> {
        self.inner.port
    }

    /// Returns the effective port, falling back to the well-known default.
    #[inline]
    pub fn port_or_known_default(&self) -> Option<u16> {
        self.inner
            .port
            .or_else(|| known_default_port(&self.inner.scheme))
    }

    /// Returns `true` when the URL carries no explicit port or the explicit
    /// port equals the well-known default for the scheme.
    #[inline]
    pub fn is_default_port(&self) -> bool {
        self.inner.port.is_none()
    }

    /// Returns the path component (may be empty when the backend has no path notion).
    #[inline]
    pub fn path(&self) -> &str {
        &self.inner.path
    }

    /// Returns the query without leading `?`, if present.
    #[inline]
    pub fn query(&self) -> Option<&str> {
        self.inner.query.as_deref()
    }

    /// Returns the fragment without leading `#`, if present.
    #[inline]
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
    #[inline]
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
    /// Each iterated item converts into a `(Cow, Cow)` pair (see
    /// [`IntoQueryPair`]): owned `(K, V)` pairs with `K/V: Into<Cow>` are
    /// moved in without cloning string bytes, and `&(K, V)` references with
    /// `K/V: AsRef<str>` are re-borrowed as `Cow::Borrowed` views. That
    /// covers borrowed or owned slices, `Vec`s, arrays, and lazy iterators.
    /// Containers still require one uniform element type, so for mixed
    /// types per pair (e.g. a `"lit"` key next to a `String` value in
    /// another pair) use [`crate::url_query`]:
    ///
    /// ```no_run
    /// # use std::borrow::Cow;
    /// # use nyquest::{Url, url_query};
    /// # let url = Url::parse("http://example.com/").unwrap();
    /// let _ = url.with_query_pairs(&[("a", "1")]).unwrap();
    /// let _ = url
    ///     .with_query_pairs(vec![("a".to_string(), "1".to_string())])
    ///     .unwrap();
    /// let _ = url
    ///     .with_query_pairs(vec![(String::from("k"), Cow::Borrowed("v"))])
    ///     .unwrap();
    /// let _ = url
    ///     .with_query_pairs((0..2).map(|i| (format!("k{i}"), format!("v{i}"))))
    ///     .unwrap();
    /// let _ = url
    ///     .with_query_pairs(url_query! {"a" => "1", "b" => 2.to_string()})
    ///     .unwrap();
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
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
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
            inner: global_backend_with_query_pairs(&self.inner, &owned)?,
        })
    }

    /// Returns a copy of this URL with its query removed.
    ///
    /// This is equivalent to `with_query_pairs` with an empty slice, but
    /// avoids the type annotation an empty slice would require
    /// (e.g. `&[] as &[(&str, &str)]`).
    /// The fragment is dropped.
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    #[inline]
    pub fn without_query(&self) -> crate::Result<Self> {
        Ok(Self {
            inner: global_backend_with_query_pairs(&self.inner, &[])?,
        })
    }

    /// Returns a copy of this URL with its query replaced by `pairs`,
    /// resolved with a custom backend value.
    ///
    /// The same platform differences as [`Url::with_query_pairs`] apply,
    /// depending on which backend value is passed.
    pub fn with_query_pairs_with<'a, I, J>(
        &self,
        backend: &impl AnyUrlBackend,
        pairs: I,
    ) -> crate::Result<Self>
    where
        I: IntoIterator<Item = J>,
        J: IntoQueryPair<'a>,
    {
        let owned: Vec<(Cow<'a, str>, Cow<'a, str>)> = pairs
            .into_iter()
            .map(IntoQueryPair::into_query_pair)
            .collect();
        Ok(Self {
            inner: backend
                .with_query_pairs(&self.inner, &owned)
                .map_err(crate::Error::from)?,
        })
    }

    /// Returns a copy of this URL with its query removed,
    /// resolved with a custom backend value.
    pub fn without_query_with(&self, backend: &impl AnyUrlBackend) -> crate::Result<Self> {
        Ok(Self {
            inner: backend
                .with_query_pairs(&self.inner, &[])
                .map_err(crate::Error::from)?,
        })
    }

    /// Percent-encodes a single URL component using the global backend.
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn escape(s: impl AsRef<str>) -> String {
        global_backend_escape(s.as_ref())
    }

    /// Percent-encodes a single URL component using a custom backend value.
    pub fn escape_with(backend: &impl AnyUrlBackend, s: impl AsRef<str>) -> String {
        backend.escape_component(s.as_ref())
    }

    /// Reverses [`Url::escape`] using the global backend.
    ///
    /// # Panics
    ///
    /// Panics if no backend is registered.
    pub fn unescape(s: impl AsRef<str>) -> crate::Result<String> {
        global_backend_unescape(s.as_ref())
    }

    /// Reverses [`Url::escape_with`] using a custom backend value.
    pub fn unescape_with(
        backend: &impl AnyUrlBackend,
        s: impl AsRef<str>,
    ) -> crate::Result<String> {
        backend
            .unescape_component(s.as_ref())
            .map_err(crate::Error::from)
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
/// ```no_run
/// # use nyquest::{Url, url_query};
/// # let url = Url::parse("http://example.com/").unwrap();
/// let _ = url.with_query_pairs(url_query! {"a" => "1"}).unwrap();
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
