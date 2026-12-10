//! `url` feature support for the WinRT backend, backed by `Windows.Foundation.Uri`.

use nyquest_interface::url::{normalize_port, ParsedUrl};
use nyquest_interface::{Error as NyquestError, Result as NyquestResult};
use windows::{core::HSTRING, Foundation::Uri};

fn uri_from_str(s: &str) -> NyquestResult<Uri> {
    Uri::CreateUri(&HSTRING::from(s)).map_err(|_| NyquestError::InvalidUrl)
}

fn uri_join(base_href: &str, relative: &str) -> NyquestResult<Uri> {
    let base = uri_from_str(base_href)?;
    base.CombineUri(&HSTRING::from(relative))
        .map_err(|_| NyquestError::InvalidUrl)
}

fn to_parsed(uri: &Uri) -> NyquestResult<ParsedUrl> {
    if uri.Suspicious().map_err(|_| NyquestError::InvalidUrl)? {
        return Err(NyquestError::InvalidUrl);
    }
    let href = uri
        .AbsoluteCanonicalUri()
        .map_err(|_| NyquestError::InvalidUrl)?
        .to_string();
    let scheme = uri
        .SchemeName()
        .map_err(|_| NyquestError::InvalidUrl)?
        .to_string()
        .to_ascii_lowercase();
    if scheme.is_empty() {
        return Err(NyquestError::InvalidUrl);
    }
    let username = {
        let u = uri
            .UserName()
            .map_err(|_| NyquestError::InvalidUrl)?
            .to_string();
        if u.is_empty() {
            None
        } else {
            Some(u)
        }
    };
    let password = {
        let p = uri
            .Password()
            .map_err(|_| NyquestError::InvalidUrl)?
            .to_string();
        if p.is_empty() {
            None
        } else {
            Some(p)
        }
    };
    let host = uri
        .Host()
        .map_err(|_| NyquestError::InvalidUrl)?
        .to_string();
    if host.is_empty() {
        return Err(NyquestError::InvalidUrl);
    }
    let port_raw = uri.Port().map_err(|_| NyquestError::InvalidUrl)?;
    let port_raw: Option<u16> = u16::try_from(port_raw).ok();
    let port = normalize_port(&scheme, port_raw);
    let path = uri
        .Path()
        .map_err(|_| NyquestError::InvalidUrl)?
        .to_string();
    let query = {
        let q = uri
            .Query()
            .map_err(|_| NyquestError::InvalidUrl)?
            .to_string();
        strip_prefix_one(&q, '?').map(ToOwned::to_owned)
    };
    let fragment = {
        let f = uri
            .Fragment()
            .map_err(|_| NyquestError::InvalidUrl)?
            .to_string();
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
        return None;
    }
    let stripped = s.strip_prefix(prefix).unwrap_or(s);
    if stripped.is_empty() {
        None
    } else {
        Some(stripped)
    }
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
        .unwrap_or_else(|_| percent_encode_fallback(s))
}

pub(crate) fn unescape_component(s: &str) -> NyquestResult<String> {
    Uri::UnescapeComponent(&HSTRING::from(s))
        .map(|h| h.to_string())
        .map_err(|_| NyquestError::InvalidUrl)
}

fn percent_encode_fallback(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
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
}
