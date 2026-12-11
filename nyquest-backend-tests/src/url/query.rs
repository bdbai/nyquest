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
    let url = base.without_query().unwrap();
    assert_eq!(url.query(), None);
    assert!(!url.as_str().contains('?'));
}

#[test]
fn test_with_query_pairs_generic_types() {
    use std::borrow::Cow;
    let base = parse("http://example.com/");
    // Owned `String`s passed by value (moved, not cloned).
    let url = base
        .with_query_pairs(vec![
            ("a".to_string(), "1".to_string()),
            ("b".to_string(), "x".to_string()),
        ])
        .unwrap();
    assert_eq!(
        url.query_pairs(),
        vec![
            ("a".to_string(), "1".to_string()),
            ("b".to_string(), "x".to_string()),
        ]
    );
    // Borrowed slice of owned pairs.
    let owned = vec![("k".to_string(), "v".to_string())];
    let url = base.with_query_pairs(&owned).unwrap();
    assert_eq!(url.query_pairs(), vec![("k".to_string(), "v".to_string())]);
    // Mixed `String` / `Cow<str>` as raised in review, by value.
    let url = base
        .with_query_pairs(vec![(
            String::from("key"),
            Cow::<'_, str>::Borrowed("value"),
        )])
        .unwrap();
    assert_eq!(
        url.query_pairs(),
        vec![("key".to_string(), "value".to_string())]
    );
    // Array by value.
    let url = base
        .with_query_pairs([(String::from("k"), String::from("v"))])
        .unwrap();
    assert_eq!(url.query_pairs(), vec![("k".to_string(), "v".to_string())]);
    // Non-`'static` borrows: local strings borrowed as `&str`.
    let lk = String::from("nk");
    let lv = String::from("nv");
    let url = base.with_query_pairs([(lk.as_str(), lv.as_str())]).unwrap();
    assert_eq!(
        url.query_pairs(),
        vec![("nk".to_string(), "nv".to_string())]
    );
    // Lazy iterator producing owned temporaries (collected once, moved).
    let url = base
        .with_query_pairs((0..2).map(|i| (format!("k{i}"), format!("v{i}"))))
        .unwrap();
    assert_eq!(
        url.query_pairs(),
        vec![
            ("k0".to_string(), "v0".to_string()),
            ("k1".to_string(), "v1".to_string()),
        ]
    );
    // Explicitly typed empty still removes the query, though
    // `without_query` is preferred.
    let url = base
        .with_query_pairs(Vec::<(String, String)>::new())
        .unwrap();
    assert_eq!(url.query(), None);
}

#[test]
fn test_with_query_pairs_url_query_macro() {
    use std::borrow::Cow;
    let base = parse("http://example.com/");
    // Heterogeneous types per pair: literals, owned `String`s, and `Cow`.
    let url = base
        .with_query_pairs(nyquest::url_query! {
            "a" => "1",
            "b" => String::from("2"),
            String::from("c") => Cow::Borrowed("3"),
        })
        .unwrap();
    assert_eq!(
        url.query_pairs(),
        vec![
            ("a".to_string(), "1".to_string()),
            ("b".to_string(), "2".to_string()),
            ("c".to_string(), "3".to_string()),
        ]
    );
    // Non-`'static` borrows and trailing comma.
    let lv = String::from("nv");
    let url = base
        .with_query_pairs(nyquest::url_query! { "nk" => lv.as_str(), })
        .unwrap();
    assert_eq!(
        url.query_pairs(),
        vec![("nk".to_string(), "nv".to_string())]
    );
    // Empty macro invocation removes the query without annotations.
    let url = base.with_query_pairs(nyquest::url_query! {}).unwrap();
    assert_eq!(url.query(), None);
}

#[test]
fn test_with_query_pairs_special_chars() {
    let base = parse("http://example.com/");
    let url = base.with_query_pairs([("k&=", "v?/#")]).unwrap();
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
