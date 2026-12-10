use std::{borrow::Cow, ffi::CString};

use nyquest_interface::Error as NyquestError;

use crate::curl_ng::url::CurlUrl;

pub(crate) fn parse_base_url(base: &str) -> Result<CurlUrl, NyquestError> {
    let base_cstr = CString::new(base).map_err(|_| NyquestError::InvalidUrl)?;
    CurlUrl::parse_base(&base_cstr).map_err(|_| NyquestError::InvalidUrl)
}

pub(crate) fn join_url(base: Option<&CurlUrl>, relative: &str) -> Result<String, NyquestError> {
    let relative_cstr = CString::new(relative).map_err(|_| NyquestError::InvalidUrl)?;
    CurlUrl::join(base, &relative_cstr).map_err(|_| NyquestError::InvalidUrl)
}

/// Returns `true` when `url` uses an HTTPS-equivalent scheme (`https`/`wss`,
/// ASCII case-insensitive). Used for proxy tunneling decisions.
///
/// The scheme is obtained from `CURLU` (`curl_url_get CURLUPART_SCHEME`),
/// not from string prefix checks, so parsing rules match the backend.
pub(crate) fn is_secure_url(url: &str) -> bool {
    let Ok(cstr) = CString::new(url) else {
        return false;
    };
    let Ok(handle) = CurlUrl::parse_request(&cstr) else {
        return false;
    };
    let Ok(scheme) = handle.scheme() else {
        return false;
    };
    scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("wss")
}

/// Maps an `http(s)` URL to its `ws(s)` counterpart for WebSocket handshakes.
///
/// Backed by `CURLU`: the URL is parsed, the scheme is swapped with
/// `curl_url_set CURLUPART_SCHEME`, and the result is read back with
/// `curl_url_get CURLUPART_URL`. Returns `Err(InvalidUrl)` for non-HTTP
/// schemes so callers don't hand-roll `replacen`/`starts_with` checks.
#[cfg(any(feature = "async-ws", feature = "blocking-ws"))]
pub(crate) fn map_http_to_ws(url: &str) -> Result<String, NyquestError> {
    use std::ffi::CString as SchemeCString;

    let cstr = CString::new(url).map_err(|_| NyquestError::InvalidUrl)?;
    let mut handle = CurlUrl::parse_request(&cstr).map_err(|_| NyquestError::InvalidUrl)?;
    let scheme = handle.scheme().map_err(|_| NyquestError::InvalidUrl)?;
    let target = if scheme.eq_ignore_ascii_case("http") {
        "ws"
    } else if scheme.eq_ignore_ascii_case("https") {
        "wss"
    } else if scheme.eq_ignore_ascii_case("ws") || scheme.eq_ignore_ascii_case("wss") {
        return handle.get_url().map_err(|_| NyquestError::InvalidUrl);
    } else {
        return Err(NyquestError::InvalidUrl);
    };
    let target_cstr = SchemeCString::new(target).map_err(|_| NyquestError::InvalidUrl)?;
    handle
        .set_scheme(&target_cstr)
        .map_err(|_| NyquestError::InvalidUrl)?;
    handle.get_url().map_err(|_| NyquestError::InvalidUrl)
}

pub(crate) fn form_url_encode<'s>(
    easy: *mut curl_sys::CURL,
    input: impl Into<Cow<'s, str>>,
    output: &mut Vec<u8>,
) {
    use std::ffi::{c_char, CStr};

    let input = input.into();
    if input.is_empty() {
        return;
    }

    struct CurlString(*mut c_char);
    impl Drop for CurlString {
        fn drop(&mut self) {
            unsafe {
                curl_sys::curl_free(self.0 as _);
            }
        }
    }

    unsafe {
        let encoded = curl_sys::curl_easy_escape(easy, input.as_ptr() as _, input.len() as _);
        assert!(!encoded.is_null());
        let encoded = CurlString(encoded);
        let mut encoded = CStr::from_ptr(encoded.0).to_bytes();
        while let Some(idx) = memchr::memmem::find(encoded, b"%20") {
            output.extend_from_slice(&encoded[..idx]);
            output.push(b'+');
            encoded = &encoded[idx + 3..];
        }
        output.extend_from_slice(encoded);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join(base: Option<&str>, relative: &str) -> Result<String, NyquestError> {
        let base = base.map(parse_base_url).transpose()?;
        join_url(base.as_ref(), relative)
    }

    #[test]
    fn test_join_url() {
        crate::init();
        let testcases = [
            (None, "http://example.com", "http://example.com/"),
            (
                None,
                "https://example.com/path?q=1",
                "https://example.com/path?q=1",
            ),
            (Some("http://a.com"), "https://b.com", "https://b.com/"),
            (Some("http://a.com"), "//b.com", "http://b.com/"),
            (Some("https://a.com"), "//b.com", "https://b.com/"),
            (Some("http://a.com"), "/b", "http://a.com/b"),
            (Some("http://a.com/a/b"), "/c", "http://a.com/c"),
            (Some("http://a.com?q=1"), "/c", "http://a.com/c"),
            // RFC 3986 resolution: relative paths merge against the base path,
            // `..`/`.` segments are normalized.
            (Some("http://a.com/a/b"), "c", "http://a.com/a/c"),
            (Some("http://a.com/a/b/"), "c", "http://a.com/a/b/c"),
            (Some("http://a.com/a/b"), "../c", "http://a.com/c"),
            (Some("http://a.com/a/b"), "./c", "http://a.com/a/c"),
            (Some("http://a.com/a/b?q=1"), "c", "http://a.com/a/c"),
            (Some("http://a.com?q=1"), "c", "http://a.com/c"),
            (Some("http://a.com/a/b"), "c?q=1", "http://a.com/a/c?q=1"),
            (Some("ws://a.com"), "/ws", "ws://a.com/ws"),
            (Some("http://a.com"), "ws://b.com/ws", "ws://b.com/ws"),
        ];
        for (base, relative, expected) in testcases {
            assert_eq!(
                join(base, relative).unwrap(),
                expected,
                "{}, {relative}, {expected}",
                base.unwrap_or("None"),
            );
        }
    }

    #[test]
    fn test_join_url_invalid() {
        crate::init();
        // Schemeless base fails fast at parse time.
        assert!(parse_base_url("a.com").is_err());
        assert!(parse_base_url("http://a.com\0").is_err());
        // Relative with NUL is rejected.
        let base = parse_base_url("http://a.com").unwrap();
        assert!(join_url(Some(&base), "/b\0").is_err());
        // Relative path without base has no host to resolve against.
        assert!(join(None, "/only-path").is_err());
        assert!(join(None, "not a url ^").is_err());
    }
}
