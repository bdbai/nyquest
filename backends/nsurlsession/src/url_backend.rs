//! `url` feature support for the NSURLSession backend, backed by `NSURL`.

use std::borrow::Cow;

use nyquest_interface::url::{normalize_port, ParsedUrl};
use nyquest_interface::{Error as NyquestError, Result as NyquestResult};
use objc2::rc::Retained;
use objc2_foundation::{
    NSArray, NSCharacterSet, NSMutableCharacterSet, NSString, NSURLComponents, NSURLQueryItem,
    NSURL,
};

fn ns_to_string(s: &objc2_foundation::NSString) -> String {
    s.to_string()
}

fn opt_ns(s: Option<objc2::rc::Retained<NSString>>) -> Option<String> {
    // Preserve empty (`Some("")`) vs missing (`None`); callers for
    // href/scheme/host filter empties separately since empty there is invalid.
    s.map(|v| ns_to_string(&v))
}

fn to_parsed(url: &NSURL) -> NyquestResult<ParsedUrl> {
    let href = url
        .absoluteString()
        .map(|s| ns_to_string(&s))
        .filter(|s| !s.is_empty())
        .ok_or(NyquestError::InvalidUrl)?;
    let scheme = url
        .scheme()
        .map(|s| ns_to_string(&s).to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .ok_or(NyquestError::InvalidUrl)?;
    let host = url
        .host()
        .map(|s| ns_to_string(&s))
        .filter(|s| !s.is_empty())
        .ok_or(NyquestError::InvalidUrl)?;
    let port: Option<u16> = url
        .port()
        .map(|n| n.unsignedShortValue())
        .filter(|&p| p != 0);
    let port = normalize_port(&scheme, port);
    let path = url.path().map(|s| ns_to_string(&s)).unwrap_or_default();
    let path = if path.is_empty() { String::new() } else { path };
    let query = opt_ns(url.query());
    let fragment = opt_ns(url.fragment());
    let username = opt_ns(url.user());
    let password = opt_ns(url.password());
    Ok(ParsedUrl {
        href,
        scheme,
        username,
        password,
        host,
        port,
        path,
        query,
        fragment,
    })
}

fn parse_ns(s: &str) -> NyquestResult<objc2::rc::Retained<NSURL>> {
    NSURL::URLWithString(&NSString::from_str(s)).ok_or(NyquestError::InvalidUrl)
}

pub(crate) fn parse_url(s: &str) -> NyquestResult<ParsedUrl> {
    let url = parse_ns(s)?;
    to_parsed(&url)
}

pub(crate) fn join_url(base_href: &str, relative: &str) -> NyquestResult<ParsedUrl> {
    let base = parse_ns(base_href)?;
    let joined =
        NSURL::URLWithString_relativeToURL(&NSString::from_str(relative), Some(base.as_ref()))
            .ok_or(NyquestError::InvalidUrl)?;
    // `absoluteURL` normalizes against the base; fall back to the joined URL.
    let absolute = joined.absoluteURL().unwrap_or(joined);
    to_parsed(&absolute)
}

fn unreserved_set() -> objc2::rc::Retained<NSCharacterSet> {
    let set = NSMutableCharacterSet::alphanumericCharacterSet();
    set.addCharactersInString(&NSString::from_str("-._~"));
    set.downcast().unwrap()
}

pub(crate) fn escape_component(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    NSString::from_str(s)
        .stringByAddingPercentEncodingWithAllowedCharacters(&unreserved_set())
        .map(|v| ns_to_string(&v))
        .unwrap_or_default()
}

pub(crate) fn unescape_component(s: &str) -> NyquestResult<String> {
    if s.is_empty() {
        return Ok(String::new());
    }
    NSString::from_str(s)
        .stringByRemovingPercentEncoding()
        .map(|v| ns_to_string(&v))
        .ok_or(NyquestError::InvalidUrl)
}

pub(crate) fn query_pairs(url: &ParsedUrl) -> Vec<(String, String)> {
    // Native `NSURLComponents.queryItems` is kept as-is (no `form_urlencoded`
    // dependency). Known divergence from form semantics, documented on
    // `AnyUrlBackend`: RFC 3986 leaves `+` literal (it does not mean space)
    // and encodes space as `%20`, so `+`/space handling differs from the
    // other backends.
    let components = NSURLComponents::componentsWithString(&NSString::from_str(&url.href));
    let Some(components) = components else {
        return Vec::new();
    };
    // `to_vec` (unlike `iter`) needs no extra crate feature.
    let items: Vec<Retained<NSURLQueryItem>> = components
        .queryItems()
        .map(|array| array.to_vec())
        .unwrap_or_default();
    items
        .into_iter()
        .map(|item| {
            let name = ns_to_string(&item.name());
            // A pair without `=` carries a nil value.
            let value = item.value().map(|v| ns_to_string(&v)).unwrap_or_default();
            (name, value)
        })
        .collect()
}

pub(crate) fn with_query_pairs(
    base: &ParsedUrl,
    pairs: &[(Cow<'_, str>, Cow<'_, str>)],
) -> NyquestResult<ParsedUrl> {
    let components = NSURLComponents::componentsWithString(&NSString::from_str(&base.href))
        .ok_or(NyquestError::InvalidUrl)?;
    if pairs.is_empty() {
        components.setQueryItems(None);
    } else {
        // Native `queryItemWithName:value:` is kept as-is. Known divergence
        // from form semantics, documented on `AnyUrlBackend`: `+` stays
        // literal (form requires `%2B`) and space becomes `%20` (form
        // requires `+`).
        let items: Vec<Retained<NSURLQueryItem>> = pairs
            .iter()
            .map(|(k, v)| {
                NSURLQueryItem::queryItemWithName_value(
                    &NSString::from_str(k),
                    Some(&NSString::from_str(v)),
                )
            })
            .collect();
        components.setQueryItems(Some(&NSArray::from_retained_slice(&items)));
    }
    // The facade contract drops the fragment when replacing the query.
    components.setFragment(None);
    let url = components.URL().ok_or(NyquestError::InvalidUrl)?;
    to_parsed(&url)
}

impl nyquest_interface::url::AnyUrlBackend for crate::NSUrlSessionBackend {
    fn parse_url(&self, s: &str) -> NyquestResult<ParsedUrl> {
        parse_url(s)
    }

    fn join_url(&self, base_href: &str, relative: &str) -> NyquestResult<ParsedUrl> {
        join_url(base_href, relative)
    }

    fn escape_component(&self, s: &str) -> String {
        escape_component(s)
    }

    fn unescape_component(&self, s: &str) -> NyquestResult<String> {
        unescape_component(s)
    }

    fn query_pairs(&self, url: &ParsedUrl) -> Vec<(String, String)> {
        query_pairs(url)
    }

    fn with_query_pairs(
        &self,
        base: &ParsedUrl,
        pairs: &[(Cow<'_, str>, Cow<'_, str>)],
    ) -> NyquestResult<ParsedUrl> {
        with_query_pairs(base, pairs)
    }
}
