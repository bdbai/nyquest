//! URL parsing utilities for WinHTTP backend.

use std::ptr::null_mut;
use std::slice;

use nyquest_interface::Error as NyquestError;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::UI::Shell::*;

/// Parsed URL components.
pub(crate) struct ParsedUrl<'b> {
    pub host: &'b [u16],
    pub port: u16,
    pub path_and_query: &'b [u16],
    pub is_secure: bool,
}

impl<'b> ParsedUrl<'b> {
    /// Parses a URL string into its components using WinHttpCrackUrl.
    pub fn parse(url_wide: &'b [u16]) -> Option<Self> {
        let mut components;
        let result;
        unsafe {
            components = URL_COMPONENTS {
                dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
                lpszScheme: null_mut(),
                dwSchemeLength: u32::MAX,
                nScheme: 0,
                lpszHostName: null_mut(),
                dwHostNameLength: u32::MAX,
                nPort: 0,
                lpszUserName: null_mut(),
                dwUserNameLength: 0,
                lpszPassword: null_mut(),
                dwPasswordLength: 0,
                lpszUrlPath: null_mut(),
                dwUrlPathLength: u32::MAX,
                lpszExtraInfo: null_mut(),
                // Keep this 0: WinHttpCrackUrl then includes any query/fragment
                // in lpszUrlPath, so it already serves as path-and-query.
                // Requesting extra info separately and concatenating yields
                // identical output plus a needless allocation (verified).
                dwExtraInfoLength: 0,
            };

            result = WinHttpCrackUrl(
                url_wide.as_ptr(),
                u32::try_from(url_wide.len()).unwrap_or(u32::MAX),
                0,
                &mut components,
            )
        }

        if result == 0 {
            return None;
        }

        // Determine if secure based on scheme
        // WinHttpCrackUrl uses INTERNET_SCHEME_* constants from WinInet
        // HTTP = 1, HTTPS = 2 (not WinHTTP's constants!)
        let is_secure = components.nScheme == 2; // INTERNET_SCHEME_HTTPS from WinInet

        // Use the port from the structure, or default based on scheme
        let port = if components.nPort == 0 {
            if is_secure {
                443
            } else {
                80
            }
        } else {
            components.nPort
        };

        unsafe {
            let host = slice::from_raw_parts(
                components.lpszHostName,
                components.dwHostNameLength as usize,
            );
            let path = if components.dwUrlPathLength == 0 {
                &[b'/' as u16]
            } else {
                slice::from_raw_parts(components.lpszUrlPath, components.dwUrlPathLength as usize)
            };

            Some(ParsedUrl {
                host,
                port,
                path_and_query: path,
                is_secure,
            })
        }
    }
}

/// Extracts the URL scheme via `UrlGetPartW(URL_PART_SCHEME)` (Shlwapi).
///
/// Unlike a handwritten `find("://")` scan, scheme parsing follows the
/// platform's URL rules and supports any scheme (`http`, `ws`, `ftp`,
/// custom, …). Returns `None` for relative references, invalid URLs, or
/// interior NULs.
#[cfg(any(feature = "url", feature = "async-ws", feature = "blocking-ws"))]
pub(crate) fn url_scheme(url: &str) -> Option<String> {
    if url.contains('\0') {
        return None;
    }
    let wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let mut out = [0u16; 128];
    let mut out_len = out.len() as u32;
    let hr = unsafe {
        UrlGetPartW(
            wide.as_ptr(),
            out.as_mut_ptr(),
            &mut out_len,
            URL_PART_SCHEME as u32,
            0,
        )
    };
    if hr != 0 {
        return None;
    }
    let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    if end == 0 {
        return None;
    }
    String::from_utf16(&out[..end])
        .ok()
        .filter(|s| !s.is_empty())
}

/// Returns `true` for absolute URLs (those carrying a scheme).
///
/// Backed by `UrlIsW(URLIS_URL)` (Shlwapi), not by a handwritten scheme
/// allow-list, so any platform-recognized absolute URL bypasses base
/// combination in [`concat_url`] and takes the replace-base path in the
/// `url` backend.
pub(crate) fn is_absolute_url(s: &str) -> bool {
    if s.contains('\0') {
        return false;
    }
    let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { UrlIsW(wide.as_ptr(), URLIS_URL) != 0 }
}

/// Maps a `ws(s)://` URL to its `http(s)` counterpart for WinHTTP requests.
/// Returns `None` when the scheme is not `ws`/`wss`; the caller then falls
/// back to normal relative resolution.
///
/// Scheme detection comes from `UrlGetPartW` ([`url_scheme`]); only the
/// `://`-suffix splice uses the backend-provided scheme length, never a
/// hardcoded `"ws://"` prefix scan.
#[cfg(any(feature = "async-ws", feature = "blocking-ws"))]
pub(crate) fn map_ws_to_http(url: &str) -> Option<String> {
    let scheme = url_scheme(url)?;
    let rest = url.get(scheme.len()..)?.strip_prefix("://")?;
    if scheme.eq_ignore_ascii_case("ws") {
        Some(format!("http://{rest}"))
    } else if scheme.eq_ignore_ascii_case("wss") {
        Some(format!("https://{rest}"))
    } else {
        None
    }
}

/// Concatenates base URL with relative URI using UrlCombineW.
///
/// `UrlCombineW` natively resolves absolute relatives (returns them as-is),
/// so no handwritten `is_absolute_url` pre-check is needed: when a base is
/// present we always try the platform combiner first and fall back to the
/// relative as-is when the combiner rejects it (e.g. unknown scheme),
/// letting downstream `WinHttpCrackUrl` validation decide.
pub(crate) fn concat_url(
    base_url_wide: Option<&[u16]>,
    relative_uri: &str,
) -> Result<Vec<u16>, NyquestError> {
    let mut relative_wide: Vec<u16> = relative_uri
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    if let Some(base_wide) = base_url_wide {
        if !base_wide.ends_with(&[0]) {
            panic!("base_url must be null-terminated wide string");
        }

        // Allocate buffer for combined URL
        let estimated_len = base_wide.len() * 2 + relative_wide.len() + 2;
        let mut buffer_len = u32::try_from(estimated_len).map_err(|_| NyquestError::InvalidUrl)?;
        let mut buffer = vec![0u16; estimated_len];

        let result = unsafe {
            UrlCombineW(
                base_wide.as_ptr(),
                relative_wide.as_ptr(),
                buffer.as_mut_ptr(),
                &mut buffer_len,
                0, // dwFlags
            )
        };

        if result == 0 {
            // S_OK = 0, find the null terminator
            let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
            buffer.truncate(len);
            buffer.shrink_to_fit();
            return Ok(buffer);
        }
        // Combiner rejected it: treat as absolute-with-unknown-scheme or
        // invalid and return the relative as-is for downstream validation.
        if is_absolute_url(relative_uri) {
            relative_wide.pop();
            return Ok(relative_wide);
        }
        return Err(NyquestError::InvalidUrl);
    }

    relative_wide.pop();
    Ok(relative_wide)
}

#[cfg(test)]
mod tests {
    use super::*;

    use widestring::{u16cstr, u16str};

    #[test]
    fn test_parse_http_url() {
        let url = ParsedUrl::parse(u16cstr!("http://example.com/path").as_slice()).unwrap();
        assert_eq!(url.host, u16cstr!("example.com").as_slice());
        assert_eq!(url.port, 80);
        assert_eq!(url.path_and_query, u16cstr!("/path").as_slice());
        assert!(!url.is_secure);
    }

    #[test]
    fn test_parse_https_url_with_port() {
        let url = ParsedUrl::parse(u16cstr!("https://example.com:8443/api/v1").as_slice()).unwrap();
        assert_eq!(url.host, u16cstr!("example.com").as_slice());
        assert_eq!(url.port, 8443);
        assert_eq!(url.path_and_query, u16cstr!("/api/v1").as_slice());
        assert!(url.is_secure);
    }

    #[test]
    fn test_parse_url_no_path() {
        let url = ParsedUrl::parse(u16cstr!("https://example.com?1").as_slice()).unwrap();
        assert_eq!(url.host, u16cstr!("example.com").as_slice());
        assert_eq!(url.port, 443);
        assert_eq!(url.path_and_query, u16cstr!("?1").as_slice());
        assert!(url.is_secure);
    }

    #[test]
    fn test_concat_url() {
        assert_eq!(
            concat_url(
                Some(u16cstr!("https://api.example.com").as_slice_with_nul()),
                "/users"
            )
            .unwrap(),
            u16str!("https://api.example.com/users").as_slice()
        );
        assert_eq!(
            concat_url(
                Some(u16cstr!("https://api.example.com/aa").as_slice_with_nul()),
                "users?id=1"
            )
            .unwrap(),
            u16str!("https://api.example.com/users?id=1").as_slice()
        );
        assert_eq!(
            concat_url(None, "https://example.com/path").unwrap(),
            u16str!("https://example.com/path").as_slice()
        );
        assert_eq!(
            concat_url(
                Some(u16cstr!("https://api.example.com").as_slice_with_nul()),
                "ws://example.com/ws"
            )
            .unwrap(),
            u16str!("ws://example.com/ws").as_slice()
        );
        assert_eq!(
            concat_url(
                Some(u16cstr!("https://api.example.com").as_slice_with_nul()),
                "wss://example.com/ws"
            )
            .unwrap(),
            u16str!("wss://example.com/ws").as_slice()
        );
    }
}
