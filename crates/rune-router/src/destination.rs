//! Typed destination values and encoding for internal locations.

use std::borrow::Cow;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

/// Characters kept unescaped in a dynamic path segment or query value.
///
/// RFC 3986 unreserved characters survive unchanged; everything else,
/// including non-ASCII bytes, is percent-encoded with uppercase hex digits.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Encodes `value` as one dynamic path segment.
///
/// Do not pass a whole location; build each path segment and query value
/// separately so delimiters stay structural.
///
/// ```
/// use rune_router::encode_segment;
///
/// assert_eq!(encode_segment("notes/2026"), "notes%2F2026");
/// assert_eq!(encode_segment("café"), "caf%C3%A9");
/// ```
pub fn encode_segment(value: &str) -> String {
    utf8_percent_encode(value, UNRESERVED).to_string()
}

/// Encodes `value` as one query parameter value.
///
/// Delimiters, `%`, and `+` are escaped, so [`RouteState::query`](crate::RouteState::query)
/// decodes the original value once. Encode keys and values separately; do not
/// encode a complete query string.
///
/// ```
/// use rune_router::encode_query_value;
///
/// assert_eq!(encode_query_value("a+b&c=d"), "a%2Bb%26c%3Dd");
/// ```
pub fn encode_query_value(value: &str) -> String {
    utf8_percent_encode(value, UNRESERVED).to_string()
}

/// A value that resolves to an internal router location.
///
/// `location()` returns the complete encoded internal location, including any
/// query string. Build dynamic parts with [`encode_segment`] and
/// [`encode_query_value`]. Navigation methods accept destinations directly.
///
/// ```
/// use std::borrow::Cow;
///
/// use rune_router::{Destination, encode_query_value, encode_segment};
///
/// struct Project {
///     id: &'static str,
///     tab: &'static str,
/// }
///
/// impl Destination for Project {
///     fn location(&self) -> Cow<'_, str> {
///         format!(
///             "/projects/{}?tab={}",
///             encode_segment(self.id),
///             encode_query_value(self.tab),
///         )
///         .into()
///     }
/// }
///
/// let project = Project {
///     id: "a/b",
///     tab: "files & notes",
/// };
/// assert_eq!(project.location(), "/projects/a%2Fb?tab=files%20%26%20notes");
/// ```
pub trait Destination {
    /// Returns the encoded internal location for this destination.
    fn location(&self) -> Cow<'_, str>;
}

impl Destination for str {
    fn location(&self) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}

impl Destination for String {
    fn location(&self) -> Cow<'_, str> {
        Cow::Borrowed(self.as_str())
    }
}

impl<T: Destination + ?Sized> Destination for &T {
    fn location(&self) -> Cow<'_, str> {
        T::location(*self)
    }
}

impl Destination for Cow<'_, str> {
    fn location(&self) -> Cow<'_, str> {
        Cow::Borrowed(self.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Route, Router, Screen};

    fn location_of<D: Destination + ?Sized>(destination: &D) -> Cow<'_, str> {
        destination.location()
    }

    #[test]
    fn destination_implementations_borrow_and_delegate() {
        assert_eq!(&*location_of("plain"), "plain");
        assert!(matches!(location_of("plain"), Cow::Borrowed(value) if value == "plain"));

        let owned = String::from("/projects/orbit?tab=files");
        assert_eq!(&*owned.location(), owned.as_str());
        assert!(matches!(owned.location(), Cow::Borrowed(_)));

        let link = "/notes";
        assert_eq!(&*location_of(&link), "/notes");
        assert_eq!(&*location_of(&&owned), "/projects/orbit?tab=files");

        let cow: Cow<'_, str> = Cow::Owned("/settings".into());
        assert_eq!(&*cow.location(), "/settings");
        assert!(matches!(cow.location(), Cow::Borrowed(value) if value == "/settings"));
    }

    #[test]
    fn segment_and_query_encoding_escape_reserved_characters_once() {
        assert_eq!(encode_segment("orbit-1_2.3~"), "orbit-1_2.3~");
        assert_eq!(
            encode_segment("a/b c?d#e%f+g=h&i@j:k;l"),
            "a%2Fb%20c%3Fd%23e%25f%2Bg%3Dh%26i%40j%3Ak%3Bl"
        );
        assert_eq!(
            encode_segment("café/日本"),
            "caf%C3%A9%2F%E6%97%A5%E6%9C%AC"
        );
        assert_eq!(encode_segment("%2F"), "%252F");

        assert_eq!(encode_query_value("tab"), "tab");
        assert_eq!(
            encode_query_value("a+b&c=d e/f?g#h%i"),
            "a%2Bb%26c%3Dd%20e%2Ff%3Fg%23h%25i"
        );
        assert_eq!(encode_query_value("über&co"), "%C3%BCber%26co");

        let mut router = Router::new(vec![Route::new("/items/:id", "item")], "/", &()).unwrap();
        let location = format!(
            "/items/{}?q={}",
            encode_segment("a/b c"),
            encode_query_value("x+y&z="),
        );
        assert_eq!(
            router.go(location.as_str(), &()).unwrap(),
            crate::Outcome::Ready
        );
        let Screen::Page(page, state) = router.screen(&()) else {
            panic!("encoded destination should match the item route");
        };
        assert_eq!(*page, "item");
        assert_eq!(state.param("id"), Some("a/b c"));
        assert_eq!(state.query("q"), Some("x+y&z="));
    }
}
