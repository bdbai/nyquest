use crate::init_backend_once;

fn escape(s: &str) -> String {
    init_backend_once();
    nyquest::Url::escape(s)
}

fn unescape(s: &str) -> String {
    init_backend_once();
    nyquest::Url::unescape(s).unwrap()
}

#[test]
fn test_escape_basic() {
    assert_eq!(escape("hello world"), "hello%20world");
    assert_eq!(escape(""), "");
    // Unreserved characters are left as-is (RFC 3986).
    assert_eq!(escape("abcXYZ019-_.~"), "abcXYZ019-_.~");
}

#[test]
fn test_escape_reserved() {
    // Reserved characters are percent-encoded; accept either hex case.
    let escaped = escape("a/b?c#d");
    assert_eq!(escaped.to_ascii_uppercase(), "A%2FB%3FC%23D");
}

#[test]
fn test_unescape_basic() {
    assert_eq!(unescape("hello%20world"), "hello world");
    assert_eq!(unescape(""), "");
    assert_eq!(unescape("%41%42"), "AB");
    // Lowercase hex works too.
    assert_eq!(unescape("%2f"), "/");
}

#[test]
fn test_escape_unescape_roundtrip() {
    for original in ["", "abc", "hello world", "a/b?c=d&e#f", "münchen", "100%"] {
        let roundtripped = unescape(&escape(original));
        assert_eq!(roundtripped, original, "roundtrip of {original:?}");
    }
}
