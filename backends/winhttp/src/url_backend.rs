//! `url` feature support for the WinHTTP backend.
//!
//! Backed by `WinHttpCrackUrl` for component extraction and `UrlCombineW`
//! for relative resolution. `WinHttpCrackUrl` only understands `http`/`https`,
//! so `ws`/`wss` are cracked as their `http` counterparts and mapped back.

use std::borrow::Cow;
use std::ptr::null_mut;
use std::slice;

use nyquest_interface::url::{normalize_port, ParsedUrl};
use nyquest_interface::{Error as NyquestError, Result as NyquestResult};
use windows_sys::Win32::Networking::WinHttp::*;

use crate::url::{concat_url, is_absolute_url, url_scheme};

const UNRESERVED: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(s: &[u16]) -> String {
    String::from_utf16_lossy(s)
}

/// Cracks `url` (already wide, without trailing nul requirement) into parts.
///
/// `original_scheme` is the scheme as written by the user (lowercased), used
/// to map `ws`/`wss` back after cracking the `http`-substituted URL.
fn crack(url_wide: &[u16], original_scheme: &str) -> Option<ParsedUrl> {
    // Map ws/wss to http/https for cracking; WinHttpCrackUrl rejects others.
    let crack_scheme = match original_scheme.to_ascii_lowercase().as_str() {
        "ws" => "http",
        "wss" => "https",
        _ => original_scheme,
    };
    let needs_remap = !crack_scheme.eq_ignore_ascii_case(original_scheme);

    // Rebuild a crackable URL when remapping is needed. The `://` offset
    // comes from the backend-provided scheme length, not a handwritten scan.
    let owned_wide: Vec<u16>;
    let crack_wide: &[u16] = if needs_remap {
        let url_str = from_wide(url_wide);
        let rest = url_str
            .get(original_scheme.len()..)
            .and_then(|s| s.strip_prefix("://"))?;
        let remapped = format!("{crack_scheme}://{rest}");
        owned_wide = remapped.encode_utf16().collect();
        &owned_wide
    } else {
        url_wide
    };

    let mut components = URL_COMPONENTS {
        dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
        lpszScheme: null_mut(),
        dwSchemeLength: u32::MAX,
        nScheme: 0,
        lpszHostName: null_mut(),
        dwHostNameLength: u32::MAX,
        nPort: 0,
        lpszUserName: null_mut(),
        dwUserNameLength: u32::MAX,
        lpszPassword: null_mut(),
        dwPasswordLength: u32::MAX,
        lpszUrlPath: null_mut(),
        dwUrlPathLength: u32::MAX,
        lpszExtraInfo: null_mut(),
        dwExtraInfoLength: u32::MAX,
    };
    let ok = unsafe {
        WinHttpCrackUrl(
            crack_wide.as_ptr(),
            u32::try_from(crack_wide.len()).unwrap_or(u32::MAX),
            0,
            &mut components,
        )
    };
    if ok == 0 {
        return None;
    }
    {
        let host = wide_part(components.lpszHostName, components.dwHostNameLength);
        let username = wide_part(components.lpszUserName, components.dwUserNameLength);
        let password = wide_part(components.lpszPassword, components.dwPasswordLength);
        let path = wide_part(components.lpszUrlPath, components.dwUrlPathLength);
        let extra: &[u16] = wide_part(components.lpszExtraInfo, components.dwExtraInfoLength);

        let scheme = original_scheme.to_ascii_lowercase();
        let host = from_wide(host);
        if host.is_empty() {
            return None;
        }
        let username = from_wide(username);
        let password = from_wide(password);
        let mut path = from_wide(path);
        if path.is_empty() {
            path = "/".to_string();
        }
        let extra = from_wide(extra);
        let (query, fragment) = split_extra(&extra);

        let port_raw = if components.nPort == 0 {
            None
        } else {
            Some(components.nPort)
        };
        let port = normalize_port(&scheme, port_raw);

        let username_opt = opt(username);
        let password_opt = opt(password);
        let href = build_href(
            &scheme,
            username_opt.as_deref(),
            password_opt.as_deref(),
            &host,
            port,
            &path,
            query,
            fragment,
        );
        Some(ParsedUrl {
            href,
            scheme,
            username: username_opt,
            password: password_opt,
            host,
            port,
            path,
            query: query.map(ToOwned::to_owned),
            fragment: fragment.map(ToOwned::to_owned),
        })
    }
}

fn wide_part(ptr: *mut u16, len: u32) -> &'static [u16] {
    if ptr.is_null() || len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(ptr, len as usize) }
    }
}

fn opt(s: String) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn split_extra(extra: &str) -> (Option<&str>, Option<&str>) {
    if extra.is_empty() {
        return (None, None);
    }
    if let Some(rest) = extra.strip_prefix('?') {
        if let Some(hash) = rest.find('#') {
            let q = &rest[..hash];
            let f = &rest[hash + 1..];
            // Empty stays `Some("")` distinct from missing (`None`).
            (Some(q), Some(f))
        } else {
            (Some(rest), None)
        }
    } else if let Some(rest) = extra.strip_prefix('#') {
        (None, Some(rest))
    } else {
        // Should not happen (`ExtraInfo` always starts with `?`/`#` when
        // non-empty), but preserve rather than coalesce.
        (Some(extra), None)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_href(
    scheme: &str,
    username: Option<&str>,
    password: Option<&str>,
    host: &str,
    port: Option<u16>,
    path: &str,
    query: Option<&str>,
    fragment: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str(scheme);
    out.push_str("://");
    if let Some(u) = username {
        out.push_str(u);
        if let Some(p) = password {
            out.push(':');
            out.push_str(p);
        }
        out.push('@');
    } else if let Some(p) = password {
        out.push(':');
        out.push_str(p);
        out.push('@');
    }
    // Bracket IPv6 literals when needed.
    if host.contains(':') && !host.starts_with('[') {
        out.push('[');
        out.push_str(host);
        out.push(']');
    } else {
        out.push_str(host);
    }
    if let Some(port) = port {
        out.push(':');
        out.push_str(&port.to_string());
    }
    out.push_str(path);
    if let Some(q) = query {
        out.push('?');
        out.push_str(q);
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

fn parse_inner(s: &str) -> NyquestResult<ParsedUrl> {
    // Scheme comes from Shlwapi (`UrlGetPartW`), not a handwritten scan.
    let scheme = url_scheme(s).ok_or(NyquestError::InvalidUrl)?;
    let scheme_lc = scheme.to_ascii_lowercase();
    match scheme_lc.as_str() {
        "http" | "https" | "ws" | "wss" | "ftp" => {}
        _ => return Err(NyquestError::InvalidUrl),
    }
    let wide: Vec<u16> = s.encode_utf16().collect();
    crack(&wide, &scheme_lc).ok_or(NyquestError::InvalidUrl)
}

pub(crate) fn parse_url(s: &str) -> NyquestResult<ParsedUrl> {
    parse_inner(s)
}

pub(crate) fn join_url(base_href: &str, relative: &str) -> NyquestResult<ParsedUrl> {
    // Absolute relative URLs (any scheme, per Shlwapi `UrlIsW`) replace base.
    if is_absolute_url(relative) {
        return parse_inner(relative);
    }
    let base_wide = wide_nul(base_href);
    let combined = concat_url(Some(&base_wide), relative)?;
    let combined_str = from_wide(&combined);
    parse_inner(&combined_str)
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
    // WinHTTP exposes no query decoder; decode the extracted query string.
    let Some(query) = url.query.as_deref() else {
        return Vec::new();
    };
    form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect()
}

pub(crate) fn with_query_pairs(
    base: &ParsedUrl,
    pairs: &[(Cow<'_, str>, Cow<'_, str>)],
) -> NyquestResult<ParsedUrl> {
    // WinHTTP exposes no query setter; splice + re-crack like the facade
    // used to. The fragment is dropped per the facade contract.
    let query = if pairs.is_empty() {
        None
    } else {
        let mut ser = form_urlencoded::Serializer::new(String::new());
        for (k, v) in pairs {
            ser.append_pair(k, v);
        }
        Some(ser.finish())
    };
    let href = nyquest_interface::url::splice_href_query(
        &base.href,
        base.fragment.is_some(),
        query.as_deref(),
    );
    parse_inner(&href)
}

impl nyquest_interface::url::AnyUrlBackend for crate::WinHttpBackend {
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
