//! URL helpers for the WinRT backend (no `url` feature required).
//!
//! Platform `Uri` handles parsing/joining; scheme checks and the
//! `http(s)` ↔ `ws(s)` mapping go through `Windows.Foundation.Uri`
//! (`SchemeName`/`AbsoluteUri`/`CreateUri`) instead of string prefix scans.

use windows::{core::HSTRING, Foundation::Uri};

/// Returns `true` when `uri` already uses a WebSocket-compatible scheme.
///
/// Detection uses `Uri.SchemeName()` (backend API), not string prefixes.
pub(crate) fn is_ws_uri(uri: &Uri) -> bool {
    uri.SchemeName()
        .map(|s| {
            let s = s.to_string();
            s.eq_ignore_ascii_case("ws") || s.eq_ignore_ascii_case("wss")
        })
        .unwrap_or(false)
}

/// Maps an `http(s)` `Uri` to its `ws(s)` counterpart.
///
/// The current scheme comes from `SchemeName()` and the remainder is split
/// off `AbsoluteUri()` at `scheme.len()` (both backend-provided), so no
/// hardcoded `"http://"` prefix scan is involved. Returns `None` for
/// non-HTTP schemes.
pub(crate) fn map_http_to_ws_uri(uri: &Uri) -> Option<Uri> {
    let scheme = uri.SchemeName().ok()?.to_string();
    let target = if scheme.eq_ignore_ascii_case("http") {
        "ws"
    } else if scheme.eq_ignore_ascii_case("https") {
        "wss"
    } else {
        return None;
    };
    let absolute = uri.AbsoluteUri().ok()?.to_string();
    // `AbsoluteUri` serializes as `<scheme>:<rest>`; `scheme` length is from
    // the backend, so this split never hand-rolls scheme detection.
    let rest = absolute.get(scheme.len()..)?;
    let ws_url = format!("{target}{rest}");
    Uri::CreateUri(&HSTRING::from(ws_url)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// String convenience: parse with `Uri` then apply [`is_ws_uri`].
    fn is_ws_scheme(url: &str) -> bool {
        Uri::CreateUri(&HSTRING::from(url))
            .map(|uri| is_ws_uri(&uri))
            .unwrap_or(false)
    }

    /// String convenience: parse with `Uri` then apply
    /// [`map_http_to_ws_uri`].
    fn map_http_to_ws(url: &str) -> Option<String> {
        let uri = Uri::CreateUri(&HSTRING::from(url)).ok()?;
        let ws_uri = map_http_to_ws_uri(&uri)?;
        ws_uri.AbsoluteUri().ok().map(|s| s.to_string())
    }

    #[test]
    fn test_map_http_to_ws() {
        assert_eq!(
            map_http_to_ws("http://a.com/x"),
            Some("ws://a.com/x".to_string())
        );
        assert_eq!(
            map_http_to_ws("https://a.com/x"),
            Some("wss://a.com/x".to_string())
        );
        assert_eq!(
            map_http_to_ws("HTTP://a.com/x"),
            Some("ws://a.com/x".to_string())
        );
        assert_eq!(map_http_to_ws("ws://a.com/x"), None);
    }

    #[test]
    fn test_is_ws_scheme() {
        assert!(is_ws_scheme("ws://a.com"));
        assert!(is_ws_scheme("WSS://a.com"));
        assert!(!is_ws_scheme("http://a.com"));
    }
}
