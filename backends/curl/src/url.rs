use std::borrow::Cow;

use nyquest_interface::Error as NyquestError;

use crate::curl_ng::url::{cstring, invalid_ctx, CurlUrl};
use crate::curl_ng::{easy_escape, easy_unescape, CurlCodeContext};

pub(crate) fn map_invalid<T>(r: Result<T, CurlCodeContext>) -> Result<T, NyquestError> {
    r.map_err(|_| NyquestError::InvalidUrl)
}

/// Appends `s` form-escaped to `out`: `curl_easy_escape` output with `%20`
/// (space) rewritten as `+`, matching `application/x-www-form-urlencoded`
/// except for `*`/`~` (libcurl follows RFC 3986 there: `*`→`%2A`, `~` kept;
/// see the `AnyUrlBackend` docs for the acknowledged platform differences).
pub(crate) fn append_form_escaped(s: &str, out: &mut Vec<u8>) {
    if s.is_empty() {
        return;
    }
    // Reuses `easy_escape` (no `form_urlencoded` dep): it leaves unreserved
    // characters as-is, matching form encoding except for space (and the
    // documented `*`/`~` difference, which is kept as native behavior).
    let escaped = easy_escape(s.as_bytes()).expect("curl_easy_escape returned null");
    let mut encoded = escaped.as_bytes();
    while let Some(idx) = memchr::memmem::find(encoded, b"%20") {
        out.extend_from_slice(&encoded[..idx]);
        out.push(b'+');
        encoded = &encoded[idx + 3..];
    }
    out.extend_from_slice(encoded);
}

/// Decodes one `application/x-www-form-urlencoded` component.
///
/// `+` means space; `%XX` is percent-decoded via libcurl (which leaves `+`
/// alone, hence the prior replacement). UTF-8 errors are lossy-replaced to
/// match `form_urlencoded::parse`.
pub(crate) fn decode_form_component(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let replaced: Vec<u8> = s
        .bytes()
        .map(|b| if b == b'+' { b' ' } else { b })
        .collect();
    let (unescaped, out_len) = easy_unescape(&replaced).expect("curl_easy_unescape returned null");
    // SAFETY: `out_len` is the length libcurl reported for this same pointer.
    let bytes = unsafe { unescaped.as_bytes_with_len(out_len) };
    String::from_utf8_lossy(bytes).into_owned()
}

fn parse_base_url_internal(base: &str) -> Result<CurlUrl, CurlCodeContext> {
    let base_cstr = cstring(base)?;
    CurlUrl::parse_base(&base_cstr)
}

pub(crate) fn parse_base_url(base: &str) -> Result<CurlUrl, NyquestError> {
    map_invalid(parse_base_url_internal(base))
}

fn join_url_internal(base: Option<&CurlUrl>, relative: &str) -> Result<String, CurlCodeContext> {
    let relative_cstr = cstring(relative)?;
    CurlUrl::join(base, &relative_cstr)
}

pub(crate) fn join_url(base: Option<&CurlUrl>, relative: &str) -> Result<String, NyquestError> {
    map_invalid(join_url_internal(base, relative))
}

/// Returns `true` when `url` uses an HTTPS-equivalent scheme (`https`/`wss`,
/// ASCII case-insensitive). Used for proxy tunneling decisions.
///
/// The scheme is obtained from `CURLU` (`curl_url_get CURLUPART_SCHEME`),
/// not from string prefix checks, so parsing rules match the backend.
pub(crate) fn is_secure_url(url: &str) -> bool {
    let Ok(cstr) = cstring(url) else {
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
fn map_http_to_ws_internal(url: &str) -> Result<String, CurlCodeContext> {
    let cstr = cstring(url)?;
    let mut handle = CurlUrl::parse_request(&cstr)?;
    let scheme = handle.scheme()?;
    let target = if scheme.eq_ignore_ascii_case("http") {
        "ws"
    } else if scheme.eq_ignore_ascii_case("https") {
        "wss"
    } else if scheme.eq_ignore_ascii_case("ws") || scheme.eq_ignore_ascii_case("wss") {
        return handle.get_url();
    } else {
        return Err(invalid_ctx("map_http_to_ws: non-HTTP scheme"));
    };
    // `target` is a static literal without interior nul; infallible in practice.
    let target_cstr = cstring(target)?;
    handle.set_scheme(&target_cstr)?;
    handle.get_url()
}

#[cfg(any(feature = "async-ws", feature = "blocking-ws"))]
pub(crate) fn map_http_to_ws(url: &str) -> Result<String, NyquestError> {
    map_invalid(map_http_to_ws_internal(url))
}

pub(crate) fn form_url_encode<'s>(input: impl Into<Cow<'s, str>>, output: &mut Vec<u8>) {
    append_form_escaped(&input.into(), output);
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
