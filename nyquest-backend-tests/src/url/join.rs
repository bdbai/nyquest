use crate::init_backend_once;

fn parse(s: &str) -> nyquest::Url {
    init_backend_once();
    nyquest::Url::parse(s).unwrap()
}

fn joined(base: &str, relative: &str) -> nyquest::Url {
    parse(base).join(relative).unwrap()
}

#[test]
fn test_join_absolute_replaces() {
    let url = joined("http://a.com/base", "https://b.com/other?q=1");
    assert_eq!(url.scheme(), "https");
    assert_eq!(url.host(), "b.com");
    assert_eq!(url.path(), "/other");
    assert_eq!(url.query(), Some("q=1"));
}

#[test]
fn test_join_absolute_path() {
    let url = joined("http://a.com/a/b?x=1", "/c");
    assert_eq!(url.host(), "a.com");
    assert_eq!(url.path(), "/c");
    // Absolute-path reference drops the base query.
    assert_eq!(url.query(), None);
}

#[test]
fn test_join_relative_merge() {
    assert_eq!(joined("http://a.com/a/b", "c").path(), "/a/c");
    assert_eq!(joined("http://a.com/a/b/", "c").path(), "/a/b/c");
}

#[test]
fn test_join_dot_segments() {
    assert_eq!(joined("http://a.com/a/b", "../c").path(), "/c");
    assert_eq!(joined("http://a.com/a/b", "./c").path(), "/a/c");
}

#[test]
fn test_join_keeps_query() {
    let url = joined("http://a.com/a/b", "c?q=1");
    assert_eq!(url.path(), "/a/c");
    assert_eq!(url.query(), Some("q=1"));
}

#[test]
fn test_join_scheme_relative() {
    // `//host` inherits the base scheme.
    let url = joined("https://a.com/x", "//b.com/y");
    assert_eq!(url.scheme(), "https");
    assert_eq!(url.host(), "b.com");
    assert_eq!(url.path(), "/y");
}

#[test]
fn test_join_invalid() {
    init_backend_once();
    let base = parse("http://a.com/");
    assert!(base.join("http://a.com\0").is_err());
}
