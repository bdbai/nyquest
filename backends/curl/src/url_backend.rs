//! `url` feature support for the curl backend, backed by `CURLU`.

use std::borrow::Cow;

use nyquest_interface::url::{normalize_port, ParsedUrl};
use nyquest_interface::{Error as NyquestError, Result as NyquestResult};

use crate::curl_ng::url::{
    cstring, invalid_ctx, CurlUrl, CURLUPART_FRAGMENT, CURLUPART_PASSWORD, CURLUPART_PORT,
    CURLUPART_QUERY, CURLUPART_USER,
};
use crate::curl_ng::{easy_escape, easy_unescape, CurlCodeContext};
use crate::url::{append_form_escaped, decode_form_component, map_invalid};

type InternalResult<T> = Result<T, CurlCodeContext>;

fn to_parsed(handle: &CurlUrl) -> InternalResult<ParsedUrl> {
    let href = handle.get_url_normalized()?;
    let scheme = handle
        .get_optional(1, "curl_url_get CURLUPART_SCHEME")?
        .ok_or_else(|| invalid_ctx("curl_url_get CURLUPART_SCHEME"))?;
    let scheme = scheme.to_ascii_lowercase();
    let host = handle.host_puny()?;
    let port_str = handle.get_optional(CURLUPART_PORT, "curl_url_get CURLUPART_PORT")?;
    let port: Option<u16> = match port_str {
        None => None,
        Some(s) => Some(s.parse::<u16>().map_err(|_| invalid_ctx("parse port"))?),
    };
    let port = normalize_port(&scheme, port);
    let username = handle.get_optional(CURLUPART_USER, "curl_url_get CURLUPART_USER")?;
    let password = handle.get_optional(CURLUPART_PASSWORD, "curl_url_get CURLUPART_PASSWORD")?;
    // Path always exists per libcurl docs (at least "/").
    let path = handle
        .get_optional(7, "curl_url_get CURLUPART_PATH")?
        .unwrap_or_else(|| "/".to_string());
    let query = handle.get_optional(CURLUPART_QUERY, "curl_url_get CURLUPART_QUERY")?;
    let fragment = handle.get_optional(CURLUPART_FRAGMENT, "curl_url_get CURLUPART_FRAGMENT")?;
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

fn parse_url_internal(s: &str) -> InternalResult<ParsedUrl> {
    let cstr = cstring(s)?;
    let handle = CurlUrl::parse_request(&cstr)?;
    to_parsed(&handle)
}

fn join_url_internal(base_href: &str, relative: &str) -> InternalResult<ParsedUrl> {
    let base_cstr = cstring(base_href)?;
    let rel_cstr = cstring(relative)?;
    let base = CurlUrl::parse_request(&base_cstr)?;
    let resolved = base.resolve(&rel_cstr)?;
    let resolved_cstr = cstring(&resolved)?;
    let handle = CurlUrl::parse_request(&resolved_cstr)?;
    to_parsed(&handle)
}

pub(crate) fn parse_url(s: &str) -> NyquestResult<ParsedUrl> {
    map_invalid(parse_url_internal(s))
}

pub(crate) fn join_url(base_href: &str, relative: &str) -> NyquestResult<ParsedUrl> {
    map_invalid(join_url_internal(base_href, relative))
}

pub(crate) fn escape_component(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let escaped = easy_escape(s.as_bytes()).expect("curl_easy_escape returned null");
    // curl_easy_escape leaves alphanumerics and `-_.~` as-is, matching
    // the facade's unreserved expectation. Normalize to uppercase hex
    // implicitly by trusting libcurl's output.
    String::from_utf8_lossy(escaped.as_bytes()).into_owned()
}

pub(crate) fn unescape_component(s: &str) -> NyquestResult<String> {
    if s.is_empty() {
        return Ok(String::new());
    }
    let (unescaped, out_len) = easy_unescape(s.as_bytes()).ok_or(NyquestError::InvalidUrl)?;
    // SAFETY: `out_len` is the length libcurl reported for this same pointer.
    let bytes = unsafe { unescaped.as_bytes_with_len(out_len) }.to_vec();
    String::from_utf8(bytes).map_err(|_| NyquestError::InvalidUrl)
}

fn query_pairs_of(url: &ParsedUrl) -> Vec<(String, String)> {
    let Some(query) = url.query.as_deref() else {
        return Vec::new();
    };
    if query.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for pair in query.split('&') {
        let (name, value) = match pair.find('=') {
            Some(idx) => (&pair[..idx], &pair[idx + 1..]),
            None => (pair, ""),
        };
        out.push((decode_form_component(name), decode_form_component(value)));
    }
    out
}

fn with_query_pairs_internal(
    base: &ParsedUrl,
    pairs: &[(Cow<'_, str>, Cow<'_, str>)],
) -> InternalResult<ParsedUrl> {
    let base_cstr = cstring(&base.href)?;
    let mut handle = CurlUrl::parse_request(&base_cstr)?;
    if pairs.is_empty() {
        handle.set_query(None)?;
    } else {
        let mut buf = Vec::new();
        for (i, (k, v)) in pairs.iter().enumerate() {
            if i != 0 {
                buf.push(b'&');
            }
            append_form_escaped(k, &mut buf);
            buf.push(b'=');
            append_form_escaped(v, &mut buf);
        }
        // Query components are ASCII after escaping (`%XX`/`+`), and a NUL
        // byte in the input becomes `%00`, so the `CString` cannot fail;
        // map defensively anyway.
        let qs = String::from_utf8(buf).map_err(|_| invalid_ctx("escaped query not UTF-8"))?;
        let qs_cstr = cstring(&qs)?;
        handle.set_query(Some(&qs_cstr))?;
    }
    // The facade contract drops the fragment when replacing the query.
    handle.clear_fragment()?;
    to_parsed(&handle)
}

impl nyquest_interface::url::AnyUrlBackend for crate::CurlBackend {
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
        query_pairs_of(url)
    }

    fn with_query_pairs(
        &self,
        base: &ParsedUrl,
        pairs: &[(Cow<'_, str>, Cow<'_, str>)],
    ) -> NyquestResult<ParsedUrl> {
        map_invalid(with_query_pairs_internal(base, pairs))
    }
}
