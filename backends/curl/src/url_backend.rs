//! `url` feature support for the curl backend, backed by `CURLU`.

use std::ffi::{c_char, CStr, CString};

use nyquest_interface::url::{normalize_port, ParsedUrl};
use nyquest_interface::{Error as NyquestError, Result as NyquestResult};

use crate::curl_ng::easy::RawEasy;
use crate::curl_ng::url::{
    CurlUrl, CURLUPART_FRAGMENT, CURLUPART_PASSWORD, CURLUPART_PORT, CURLUPART_QUERY,
    CURLUPART_USER,
};

fn parse_cstr(s: &str) -> Result<CString, NyquestError> {
    CString::new(s).map_err(|_| NyquestError::InvalidUrl)
}

fn to_parsed(handle: &CurlUrl) -> Result<ParsedUrl, NyquestError> {
    let href = handle
        .get_url_normalized()
        .map_err(|_| NyquestError::InvalidUrl)?;
    let scheme = handle
        .get_optional(1, "curl_url_get CURLUPART_SCHEME")
        .map_err(|_| NyquestError::InvalidUrl)?
        .ok_or(NyquestError::InvalidUrl)?;
    let scheme = scheme.to_ascii_lowercase();
    let host = handle.host_puny().map_err(|_| NyquestError::InvalidUrl)?;
    let port_str = handle
        .get_optional(CURLUPART_PORT, "curl_url_get CURLUPART_PORT")
        .map_err(|_| NyquestError::InvalidUrl)?;
    let port: Option<u16> = match port_str {
        None => None,
        Some(s) => Some(s.parse::<u16>().map_err(|_| NyquestError::InvalidUrl)?),
    };
    let port = normalize_port(&scheme, port);
    let username = handle
        .get_optional(CURLUPART_USER, "curl_url_get CURLUPART_USER")
        .map_err(|_| NyquestError::InvalidUrl)?;
    let password = handle
        .get_optional(CURLUPART_PASSWORD, "curl_url_get CURLUPART_PASSWORD")
        .map_err(|_| NyquestError::InvalidUrl)?;
    // Path always exists per libcurl docs (at least "/").
    let path = handle
        .get_optional(7, "curl_url_get CURLUPART_PATH")
        .map_err(|_| NyquestError::InvalidUrl)?
        .unwrap_or_else(|| "/".to_string());
    let query = handle
        .get_optional(CURLUPART_QUERY, "curl_url_get CURLUPART_QUERY")
        .map_err(|_| NyquestError::InvalidUrl)?;
    let fragment = handle
        .get_optional(CURLUPART_FRAGMENT, "curl_url_get CURLUPART_FRAGMENT")
        .map_err(|_| NyquestError::InvalidUrl)?;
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

pub(crate) fn parse_url(s: &str) -> NyquestResult<ParsedUrl> {
    let cstr = parse_cstr(s)?;
    let handle = CurlUrl::parse_request(&cstr).map_err(|_| NyquestError::InvalidUrl)?;
    to_parsed(&handle)
}

pub(crate) fn join_url(base_href: &str, relative: &str) -> NyquestResult<ParsedUrl> {
    let base_cstr = parse_cstr(base_href)?;
    let rel_cstr = parse_cstr(relative)?;
    let base = CurlUrl::parse_request(&base_cstr).map_err(|_| NyquestError::InvalidUrl)?;
    let resolved = base
        .resolve(&rel_cstr)
        .map_err(|_| NyquestError::InvalidUrl)?;
    let resolved_cstr = parse_cstr(&resolved)?;
    let handle = CurlUrl::parse_request(&resolved_cstr).map_err(|_| NyquestError::InvalidUrl)?;
    to_parsed(&handle)
}

pub(crate) fn escape_component(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    // `RawEasy::new` panics on allocation failure, matching the OOM policy
    // of the other `curl_ng` handles.
    let easy = RawEasy::new();
    unsafe {
        let escaped = curl_sys::curl_easy_escape(easy.raw(), s.as_ptr() as _, s.len() as _);
        // `curl_easy_escape` only returns NULL on OOM.
        assert!(!escaped.is_null());
        struct CurlString(*mut c_char);
        impl Drop for CurlString {
            fn drop(&mut self) {
                unsafe { curl_sys::curl_free(self.0 as _) };
            }
        }
        let escaped = CurlString(escaped);
        let bytes = CStr::from_ptr(escaped.0).to_bytes();
        // curl_easy_escape leaves alphanumerics and `-_.~` as-is, matching
        // the facade's unreserved expectation. Normalize to uppercase hex
        // implicitly by trusting libcurl's output.
        String::from_utf8_lossy(bytes).into_owned()
    }
}

pub(crate) fn unescape_component(s: &str) -> NyquestResult<String> {
    if s.is_empty() {
        return Ok(String::new());
    }
    // `RawEasy::new` panics on allocation failure, matching the OOM policy
    // of the other `curl_ng` handles.
    let easy = RawEasy::new();
    unsafe {
        let mut out_len = 0;
        let unescaped =
            curl_sys::curl_easy_unescape(easy.raw(), s.as_ptr() as _, s.len() as _, &mut out_len);
        if unescaped.is_null() {
            return Err(NyquestError::InvalidUrl);
        }
        struct CurlString(*mut c_char);
        impl Drop for CurlString {
            fn drop(&mut self) {
                unsafe { curl_sys::curl_free(self.0 as _) };
            }
        }
        let unescaped = CurlString(unescaped);
        let bytes = std::slice::from_raw_parts(unescaped.0 as *const u8, out_len as usize);
        String::from_utf8(bytes.to_vec()).map_err(|_| NyquestError::InvalidUrl)
    }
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
}
