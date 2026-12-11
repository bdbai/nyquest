//! `url` feature support for the WinRT backend, backed by `Windows.Foundation.Uri`.

use std::borrow::Cow;

use nyquest_interface::url::{normalize_port, ParsedUrl};
use nyquest_interface::{Error as NyquestError, Result as NyquestResult};
use windows::{core::HSTRING, Foundation::Uri};

fn map_invalid<T>(r: windows::core::Result<T>) -> NyquestResult<T> {
    r.map_err(|_| NyquestError::InvalidUrl)
}

fn uri_from_str(s: &str) -> NyquestResult<Uri> {
    map_invalid(Uri::CreateUri(&HSTRING::from(s)))
}

fn uri_join(base_href: &str, relative: &str) -> NyquestResult<Uri> {
    let base = uri_from_str(base_href)?;
    map_invalid(base.CombineUri(&HSTRING::from(relative)))
}

fn to_parsed(uri: &Uri) -> NyquestResult<ParsedUrl> {
    if map_invalid(uri.Suspicious())? {
        return Err(NyquestError::InvalidUrl);
    }
    let href = map_invalid(uri.AbsoluteCanonicalUri())?.to_string();
    let scheme = map_invalid(uri.SchemeName())?
        .to_string()
        .to_ascii_lowercase();
    if scheme.is_empty() {
        return Err(NyquestError::InvalidUrl);
    }
    let username = {
        let u = map_invalid(uri.UserName())?.to_string();
        if u.is_empty() {
            None
        } else {
            Some(u)
        }
    };
    let password = {
        let p = map_invalid(uri.Password())?.to_string();
        if p.is_empty() {
            None
        } else {
            Some(p)
        }
    };
    let host = map_invalid(uri.Host())?.to_string();
    if host.is_empty() {
        return Err(NyquestError::InvalidUrl);
    }
    let port_raw = map_invalid(uri.Port())?;
    let port_raw: Option<u16> = u16::try_from(port_raw).ok();
    let port = normalize_port(&scheme, port_raw);
    let path = map_invalid(uri.Path())?.to_string();
    let query = {
        let q = map_invalid(uri.Query())?.to_string();
        strip_prefix_one(&q, '?').map(ToOwned::to_owned)
    };
    let fragment = {
        let f = map_invalid(uri.Fragment())?.to_string();
        strip_prefix_one(&f, '#').map(ToOwned::to_owned)
    };
    Ok(ParsedUrl {
        href,
        scheme,
        username,
        password,
        host,
        port,
        path,
        query,
        fragment,
    })
}

fn strip_prefix_one(s: &str, prefix: char) -> Option<&str> {
    if s.is_empty() {
        // `Uri` reports "" when the component is missing.
        return None;
    }
    // Present-but-empty (e.g. `?` or `#` alone) yields `Some("")` so empty
    // stays distinct from missing (`None`).
    Some(s.strip_prefix(prefix).unwrap_or(s))
}

pub(crate) fn parse_url(s: &str) -> NyquestResult<ParsedUrl> {
    to_parsed(&uri_from_str(s)?)
}

pub(crate) fn join_url(base_href: &str, relative: &str) -> NyquestResult<ParsedUrl> {
    to_parsed(&uri_join(base_href, relative)?)
}

pub(crate) fn escape_component(s: &str) -> String {
    Uri::EscapeComponent(&HSTRING::from(s))
        .map(|h| h.to_string())
        .unwrap_or_default()
}

pub(crate) fn unescape_component(s: &str) -> NyquestResult<String> {
    Uri::UnescapeComponent(&HSTRING::from(s))
        .map(|h| h.to_string())
        .map_err(|_| NyquestError::InvalidUrl)
}

pub(crate) fn query_pairs(url: &ParsedUrl) -> Vec<(String, String)> {
    // `Uri.QueryParsed` decodes `+`/`%XX` with form semantics natively, so no
    // `form_urlencoded` dependency is needed.
    let uri = match uri_from_str(&url.href) {
        Ok(uri) => uri,
        // `href` was produced by this backend, so parsing cannot fail in
        // practice; degrade to empty rather than panicking.
        Err(_) => return Vec::new(),
    };
    let decoded = match map_invalid(uri.QueryParsed()) {
        Ok(decoded) => decoded,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::with_capacity(map_invalid(decoded.Size()).unwrap_or(0) as usize);
    let iter = match decoded.First() {
        Ok(iter) => iter,
        Err(_) => return out,
    };
    while iter.HasCurrent().unwrap_or(false) {
        let Ok(entry) = iter.Current() else {
            break;
        };
        // Entries are backend-decoded; a missing value degrades to `""`,
        // matching `form_urlencoded` behavior for a bare `?name`.
        let name = entry.Name().map(|h| h.to_string()).unwrap_or_default();
        let value = entry.Value().map(|h| h.to_string()).unwrap_or_default();
        out.push((name, value));
        if iter.MoveNext().is_err() {
            break;
        }
    }
    out
}

fn encode_query_component(s: &str, out: &mut String) {
    // `Uri.EscapeComponent` leaves unreserved characters as-is (RFC 3986:
    // `~` kept, `*`→`%2A`; see the `AnyUrlBackend` docs for the acknowledged
    // platform differences); form encoding additionally rewrites space
    // (`%20`) as `+`. Native behavior is kept as-is.
    let escaped = escape_component(s);
    let mut rest = escaped.as_str();
    while let Some(idx) = rest.find("%20") {
        out.push_str(&rest[..idx]);
        out.push('+');
        rest = &rest[idx + 3..];
    }
    out.push_str(rest);
}

pub(crate) fn with_query_pairs(
    base: &ParsedUrl,
    pairs: &[(Cow<'_, str>, Cow<'_, str>)],
) -> NyquestResult<ParsedUrl> {
    let query = if pairs.is_empty() {
        None
    } else {
        let mut buf = String::new();
        for (i, (k, v)) in pairs.iter().enumerate() {
            if i != 0 {
                buf.push('&');
            }
            encode_query_component(k, &mut buf);
            buf.push('=');
            encode_query_component(v, &mut buf);
        }
        Some(buf)
    };
    // `Uri` is immutable with no query setter, so splice + re-parse like the
    // facade used to; the fragment is dropped per the facade contract.
    let href = nyquest_interface::url::splice_href_query(
        &base.href,
        base.fragment.is_some(),
        query.as_deref(),
    );
    to_parsed(&uri_from_str(&href)?)
}

impl nyquest_interface::url::AnyUrlBackend for crate::WinrtBackend {
    fn parse_url(&self, s: &str) -> NyquestResult<ParsedUrl> {
        parse_url(s)
    }

    fn join_url(&self, base_href: &str, relative: &str) -> NyquestResult<ParsedUrl> {
        join_url(base_href, relative)
    }

    fn escape_component(&self, s: &str) -> String {
        escape_component(s)
    }

    fn unescape_component(&self, s: &str) -> NyquestResult<String> {
        unescape_component(s)
    }

    fn query_pairs(&self, url: &ParsedUrl) -> Vec<(String, String)> {
        query_pairs(url)
    }

    fn with_query_pairs(
        &self,
        base: &ParsedUrl,
        pairs: &[(Cow<'_, str>, Cow<'_, str>)],
    ) -> NyquestResult<ParsedUrl> {
        with_query_pairs(base, pairs)
    }
}
