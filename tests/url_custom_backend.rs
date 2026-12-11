#![cfg(feature = "url")]

use std::borrow::Cow;

use nyquest_interface::url::{AnyUrlBackend, ParsedUrl};

#[derive(Debug, Clone, Default)]
struct EchoBackend;
impl AnyUrlBackend for EchoBackend {
    fn parse_url(&self, s: &str) -> nyquest_interface::Result<ParsedUrl> {
        Ok(ParsedUrl {
            href: s.to_string(),
            scheme: "echo".to_string(),
            username: None,
            password: None,
            host: "echo.invalid".to_string(),
            port: None,
            path: "/".to_string(),
            query: None,
            fragment: None,
        })
    }
    fn join_url(&self, base_href: &str, relative: &str) -> nyquest_interface::Result<ParsedUrl> {
        self.parse_url(&format!("{base_href}{relative}"))
    }
    fn escape_component(&self, s: &str) -> String {
        format!("E{s}")
    }
    fn unescape_component(&self, _s: &str) -> nyquest_interface::Result<String> {
        Ok("U".to_string())
    }
    fn query_pairs(&self, _url: &ParsedUrl) -> Vec<(String, String)> {
        Vec::new()
    }
    fn with_query_pairs(
        &self,
        base: &ParsedUrl,
        _pairs: &[(Cow<'_, str>, Cow<'_, str>)],
    ) -> nyquest_interface::Result<ParsedUrl> {
        self.parse_url(&base.href)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_with_custom_backend() {
        let backend = EchoBackend;
        let url: nyquest::Url<&EchoBackend> =
            nyquest::Url::parse_with_backend(&backend, "echo://x").unwrap();
        assert_eq!(url.scheme(), "echo");
        assert_eq!(url.host(), "echo.invalid");
        let url = url.use_backend(&backend);
        let joined = url.join("/y").unwrap();
        assert_eq!(joined.as_str(), "echo://x/y");
        assert_eq!(nyquest::Url::escape_with_backend(&backend, "a"), "Ea");
        assert_eq!(
            nyquest::Url::unescape_with_backend(&backend, "a").unwrap(),
            "U"
        );
    }
}
