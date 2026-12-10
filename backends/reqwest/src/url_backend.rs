//! `url` feature support for the reqwest backend, backed by `reqwest::Url`.

use nyquest_interface::url::ParsedUrl;
use nyquest_interface::{Error as NyquestError, Result as NyquestResult};

// Component escaping (RFC 3986 unreserved set kept as-is).
const UNRESERVED: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

fn to_parsed(url: &url::Url) -> ParsedUrl {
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

pub(crate) fn parse_url(s: &str) -> NyquestResult<ParsedUrl> {
    let url = url::Url::parse(s).map_err(|_| NyquestError::InvalidUrl)?;
    Ok(to_parsed(&url))
}

pub(crate) fn join_url(base_href: &str, relative: &str) -> NyquestResult<ParsedUrl> {
    let base = url::Url::parse(base_href).map_err(|_| NyquestError::InvalidUrl)?;
    let joined = base.join(relative).map_err(|_| NyquestError::InvalidUrl)?;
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
}
