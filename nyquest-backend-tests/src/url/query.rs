use crate::init_backend_once;

fn parse(s: &str) -> nyquest::Url {
    init_backend_once();
    nyquest::Url::parse(s).unwrap()
}

#[test]
#[cfg(not(feature = "nsurlsession"))] // Native `queryItems` leaves `+` literal
                                      // instead of decoding it as space (see
                                      // `AnyUrlBackend::query_pairs` docs).
fn test_query_pairs_decoding() {
    // `+` means space, `%XX` is percent-decoded (form semantics).
    let url = parse("http://example.com/?a=1&b=hello+world&c=%26%3D");
    assert_eq!(
        url.query_pairs(),
        vec![
            ("a".to_string(), "1".to_string()),
            ("b".to_string(), "hello world".to_string()),
            ("c".to_string(), "&=".to_string()),
        ]
    );
}

// NSURLSession keeps its native `queryItems` as-is: a literal `+` stays `+`
// (RFC 3986) instead of meaning space, so the form-style `+` decoding above
// does not apply there (see `AnyUrlBackend::query_pairs` docs).
#[test]
#[cfg(not(feature = "nsurlsession"))]
fn test_query_pairs_plus_means_space() {
    let url = parse("http://example.com/?a=hello+world&b=a%2Bb");
    assert_eq!(
        url.query_pairs(),
        vec![
            ("a".to_string(), "hello world".to_string()),
            ("b".to_string(), "a+b".to_string()),
        ]
    );
}

#[test]
fn test_query_pairs_empty() {
    let url = parse("http://example.com/path");
    assert_eq!(url.query(), None);
    assert!(url.query_pairs().is_empty());
}

#[test]
#[cfg(not(feature = "nsurlsession"))] // Native `queryItemWithName:value:`
                                      // encodes space as `%20` instead of `+`
                                      // (see `AnyUrlBackend` docs).
fn test_with_query_pairs_roundtrip() {
    let base = parse("http://example.com/path?old=1#keep");
    // `with_query_pairs` replaces the query; the fragment is dropped by
    // the splice-and-reparse path (documented behavior).
    let url = base
        .with_query_pairs(&[("a", "1"), ("b", "hello world")])
        .unwrap();
    assert_eq!(url.query(), Some("a=1&b=hello+world"));
    assert_eq!(
        url.query_pairs(),
        vec![
            ("a".to_string(), "1".to_string()),
            ("b".to_string(), "hello world".to_string()),
        ]
    );
    assert!(url.as_str().contains("?a=1&b=hello+world"));
}

#[test]
fn test_with_query_pairs_removes_query() {
    let base = parse("http://example.com/path?old=1");
    let url = base.with_query_pairs(&[]).unwrap();
    assert_eq!(url.query(), None);
    assert!(!url.as_str().contains('?'));
}

#[test]
fn test_with_query_pairs_special_chars() {
    let base = parse("http://example.com/");
    let url = base.with_query_pairs(&[("k&=", "v?/#")]).unwrap();
    // Encoded form round-trips through the facade decoder.
    assert_eq!(
        url.query_pairs(),
        vec![("k&=".to_string(), "v?/#".to_string())]
    );
}

// Form-canonical `+`/space encoding: `+` becomes `%2B`, space becomes `+`.
// NSURLSession keeps its native `NSURLQueryItem` as-is (`+` stays literal,
// space becomes `%20`), so it is excluded (see `AnyUrlBackend` docs).
#[test]
#[cfg(not(feature = "nsurlsession"))]
fn test_with_query_pairs_plus_space() {
    let base = parse("http://example.com/");
    let url = base.with_query_pairs(&[("k", "a+b c")]).unwrap();
    assert_eq!(url.query(), Some("k=a%2Bb+c"));
    assert_eq!(
        url.query_pairs(),
        vec![("k".to_string(), "a+b c".to_string())]
    );
}

// Form-canonical `*`/`~` encoding: `*` stays literal, `~` becomes `%7E`.
// curl (`curl_easy_escape`) and WinRT (`Uri.EscapeComponent`) keep their
// native RFC 3986 behavior (`*`→`%2A`, `~` kept), and NSURLSession keeps its
// native `NSURLQueryItem` behavior, so they are excluded (see
// `AnyUrlBackend::with_query_pairs` docs).
#[test]
#[cfg(not(any(feature = "curl", feature = "winrt", feature = "nsurlsession")))]
fn test_with_query_pairs_star_tilde() {
    let base = parse("http://example.com/");
    let url = base.with_query_pairs(&[("k", "a*b~c")]).unwrap();
    assert_eq!(url.query(), Some("k=a*b%7Ec"));
    assert_eq!(
        url.query_pairs(),
        vec![("k".to_string(), "a*b~c".to_string())]
    );
}
