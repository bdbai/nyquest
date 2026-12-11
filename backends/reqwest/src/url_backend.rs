//! `url` feature support for the reqwest backend, backed by `reqwest::Url`.

use std::borrow::Cow;

use nyquest_interface::url::ParsedUrl;
use nyquest_interface::{Error as NyquestError, Result as NyquestResult};

// Component escaping (RFC 3986 unreserved set kept as-is).
const UNRESERVED: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

fn to_parsed(url: &reqwest::Url) -> ParsedUrl {
    let scheme = url.scheme().to_ascii_lowercase();
    let username = {
        let u = url.username();
        if u.is_empty() {
            None
        } else {
            Some(u.to_string())
        }
    };
    let password = url.password().map(|s| s.to_string());
    let host = url.host_str().unwrap_or("").to_string();
    let port = url.port();
    let path = url.path().to_string();
    let query = url.query().map(|s| s.to_string());
    let fragment = url.fragment().map(|s| s.to_string());
    ParsedUrl {
        href: url.as_str().to_string(),
        scheme,
        username,
        password,
        host,
        port,
        path,
        query,
        fragment,
    }
}

fn map_invalid<T, E>(r: Result<T, E>) -> NyquestResult<T> {
    r.map_err(|_| NyquestError::InvalidUrl)
}

pub(crate) fn parse_url(s: &str) -> NyquestResult<ParsedUrl> {
    Ok(to_parsed(&map_invalid(reqwest::Url::parse(s))?))
}

pub(crate) fn join_url(base_href: &str, relative: &str) -> NyquestResult<ParsedUrl> {
    let joined = map_invalid(reqwest::Url::parse(base_href).and_then(|base| base.join(relative)))?;
    Ok(to_parsed(&joined))
}

pub(crate) fn escape_component(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, UNRESERVED).to_string()
}

pub(crate) fn unescape_component(s: &str) -> NyquestResult<String> {
    percent_encoding::percent_decode_str(s)
        .decode_utf8()
        .map(|s| s.into_owned())
        .map_err(|_| NyquestError::InvalidUrl)
}

pub(crate) fn query_pairs(url: &ParsedUrl) -> Vec<(String, String)> {
    // `reqwest::Url` is re-exported from the `url` crate; its native
    // `query_pairs` decodes `+`/`%XX` with form semantics, so no direct
    // `form_urlencoded` dependency is needed.
    reqwest::Url::parse(&url.href)
        .map(|u| u.query_pairs().into_owned().collect())
        .unwrap_or_default()
}

pub(crate) fn with_query_pairs(
    base: &ParsedUrl,
    pairs: &[(Cow<'_, str>, Cow<'_, str>)],
) -> NyquestResult<ParsedUrl> {
    let mut url = map_invalid(reqwest::Url::parse(&base.href))?;
    if pairs.is_empty() {
        // `query_pairs_mut().clear()` would leave a bare `?` (`Some("")`);
        // `set_query(None)` removes the query entirely.
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(pairs);
    }
    // The facade contract drops the fragment when replacing the query.
    url.set_fragment(None);
    Ok(to_parsed(&url))
}

impl nyquest_interface::url::AnyUrlBackend for crate::ReqwestBackend {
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
