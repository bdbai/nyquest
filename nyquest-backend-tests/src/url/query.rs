use crate::init_backend_once;

fn parse(s: &str) -> nyquest::Url {
    init_backend_once();
    nyquest::Url::parse(s).unwrap()
}

#[test]
fn test_query_pairs_decoding() {
    // Facade-level decoding is backend-independent: `+` means space,
    // `%XX` is percent-decoded.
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

#[test]
fn test_query_pairs_empty() {
    let url = parse("http://example.com/path");
    assert_eq!(url.query(), None);
    assert!(url.query_pairs().is_empty());
}

#[test]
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
