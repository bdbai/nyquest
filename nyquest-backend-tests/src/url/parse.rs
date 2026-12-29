use crate::init_backend_once;

fn parse(s: &str) -> nyquest::Url {
    init_backend_once();
    nyquest::Url::parse(s).unwrap()
}

#[test]
fn test_parse_ipv6_host_without_brackets() {
    let url = parse("http://[::1]:8080/path");
    assert_eq!(url.host(), "::1");
    assert_eq!(url.port(), Some(8080));
    assert_eq!(url.as_str(), "http://[::1]:8080/path");
}

#[test]
fn test_parse_basic_components() {
    let url = parse("http://example.com/path?query=1#frag");
    assert_eq!(url.scheme(), "http");
    assert_eq!(url.host(), "example.com");
    assert_eq!(url.port(), None);
    assert_eq!(url.port_or_known_default(), Some(80));
    assert!(url.is_default_port());
    assert_eq!(url.path(), "/path");
    assert_eq!(url.query(), Some("query=1"));
    assert_eq!(url.fragment(), Some("frag"));
    // Normalized href keeps the full serialization.
    assert!(url.as_str().starts_with("http://example.com/path"));
    assert!(url.as_str().contains("query=1"));
}

#[test]
fn test_parse_userinfo() {
    let url = parse("http://user:pass@example.com/");
    assert_eq!(url.username(), Some("user"));
    assert_eq!(url.password(), Some("pass"));
    assert_eq!(url.host(), "example.com");
}

#[test]
fn test_parse_no_userinfo() {
    let url = parse("https://example.com/");
    assert_eq!(url.username(), None);
    assert_eq!(url.password(), None);
    assert_eq!(url.scheme(), "https");
    assert_eq!(url.port_or_known_default(), Some(443));
}

#[test]
fn test_parse_explicit_default_port_normalized() {
    // Explicit `:80` on http normalizes to `None`, same as missing.
    let explicit = parse("http://example.com:80/");
    let missing = parse("http://example.com/");
    assert_eq!(explicit.port(), None);
    assert_eq!(missing.port(), None);
    assert!(explicit.is_default_port());
    assert_eq!(explicit.port_or_known_default(), Some(80));
}

#[test]
fn test_parse_non_default_port_kept() {
    let url = parse("http://example.com:8080/path");
    assert_eq!(url.port(), Some(8080));
    assert!(!url.is_default_port());
    assert_eq!(url.port_or_known_default(), Some(8080));
    assert!(url.as_str().contains(":8080"));
}

#[test]
fn test_parse_https_default_port() {
    let url = parse("https://example.com:443/x");
    assert_eq!(url.port(), None);
    assert_eq!(url.port_or_known_default(), Some(443));
}

#[test]
fn test_parse_unknown_scheme_keeps_port() {
    init_backend_once();
    let result = nyquest::Url::parse("custom://example.com:1234/x");
    // WinHttpCrackUrl only supports a fixed set of schemes.
    #[cfg(feature = "winhttp")]
    if result.is_err() {
        return;
    }
    let url = result.unwrap();
    assert_eq!(url.scheme(), "custom");
    assert_eq!(url.port(), Some(1234));
    assert_eq!(url.port_or_known_default(), Some(1234));
}

#[test]
#[cfg(not(feature = "curl"))] // CURLU reports no query for `?` with nothing after it,
                              // so the curl backend has to confuse empty (`Some("")`) with missing (`None`).
fn test_parse_empty_query_distinct_from_missing() {
    // Empty query (`?` with nothing after it) stays `Some("")` distinct from
    // missing (`None`) instead of coalescing empty into `None`.
    let empty = parse("http://example.com/?");
    assert_eq!(empty.query(), Some(""));
    let missing = parse("http://example.com/");
    assert_eq!(missing.query(), None);
    let empty_with_frag = parse("http://example.com/?#f");
    assert_eq!(empty_with_frag.query(), Some(""));
    assert_eq!(empty_with_frag.fragment(), Some("f"));
}

#[test]
#[cfg(not(feature = "curl"))] // CURLU reports no fragment for `#` with nothing after it,
                              // so the curl backend has to confuse empty (`Some("")`) with missing (`None`).
fn test_parse_empty_fragment_distinct_from_missing() {
    // Empty fragment (`#` with nothing after it) stays `Some("")` distinct
    // from missing (`None`).
    let empty = parse("http://example.com/#");
    assert_eq!(empty.fragment(), Some(""));
    let missing = parse("http://example.com/");
    assert_eq!(missing.fragment(), None);
    let empty_with_query = parse("http://example.com/?q=1#");
    assert_eq!(empty_with_query.query(), Some("q=1"));
    assert_eq!(empty_with_query.fragment(), Some(""));
}

#[test]
fn test_parse_invalid() {
    init_backend_once();
    assert!(nyquest::Url::parse("not a url ^").is_err());
    assert!(nyquest::Url::parse("http://example.com\0").is_err());
}

#[test]
fn test_display_debug() {
    let url = parse("http://example.com/path?q=1");
    assert_eq!(format!("{url}"), url.as_str());
    assert_eq!(url.to_string(), url.as_str());
    let debug = format!("{url:?}");
    assert!(debug.starts_with("Url(\""));
    assert!(debug.contains(url.as_str()));
}
