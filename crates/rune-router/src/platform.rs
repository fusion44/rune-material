//! Platform deep links, system Back and Rune event adapters.

use std::borrow::Cow;

use crate::{Outcome, RouteError, Router};

/// Allowlisted external origins that map deep links to internal router locations.
///
/// Each configured origin is an exact `scheme://authority` without path, query
/// or fragment. `https` and custom app schemes are accepted; `http` and
/// standard non-app schemes are refused. Incoming links must match an origin's
/// scheme and exact authority (ASCII case-insensitively, including any port).
/// Credentials, protocol-relative references, fragments, lookalike authorities
/// and invalid router locations are rejected.
///
/// ```
/// use rune_router::{DeepLink, Route, Router};
///
/// let links = DeepLink::new(["rune-nav://app", "https://nav.example.com"])?;
/// let routes = vec![Route::new("/projects", "projects")];
/// let mut router = Router::new(routes, "/", &())?;
/// links.dispatch(
///     "rune-nav://app/projects?tab=files",
///     &mut router,
///     &(),
/// )?;
/// assert_eq!(router.location(), Some("/projects?tab=files"));
/// # Ok::<(), rune_router::RouteError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeepLink {
    origins: Vec<String>,
}

impl DeepLink {
    /// Builds an allowlist from exact `scheme://authority` origins.
    ///
    /// Invalid origins are rejected with [`RouteError::InvalidLocation`] naming
    /// the offending configuration string. An empty allowlist matches nothing.
    pub fn new<I, S>(origins: I) -> Result<Self, RouteError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut allowed = Vec::new();
        for origin in origins {
            allowed.push(parse_origin(origin.as_ref())?);
        }
        Ok(Self { origins: allowed })
    }

    /// Maps an allowlisted deep-link URL to its internal router location.
    ///
    /// The URL's path and query become the location; an origin without a path
    /// maps to `/`. The returned location uses the URL's existing encoding and
    /// is validated with the same rules as router navigation.
    pub fn resolve(&self, url: &str) -> Result<String, RouteError> {
        let location = self.internal(url)?;
        crate::matcher::validate_location(&location).map_err(|_| invalid(url))?;
        Ok(location.into_owned())
    }

    fn internal<'a>(&self, url: &'a str) -> Result<Cow<'a, str>, RouteError> {
        // Compare the entire origin, not a prefix: credentials, lookalike
        // domains and unexpected ports cannot match a configured origin.
        let (_, rest) = url.split_once("://").ok_or_else(|| invalid(url))?;
        let tail = &rest[rest.find(['/', '?']).unwrap_or(rest.len())..];
        let origin = &url[..url.len() - tail.len()];
        if !self
            .origins
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(origin))
        {
            return Err(invalid(url));
        }
        Ok(match tail {
            "" => Cow::Borrowed("/"),
            query if query.starts_with('?') => Cow::Owned(format!("/{query}")),
            path => Cow::Borrowed(path),
        })
    }

    /// Maps an allowlisted URL and visits it with [`Router::go`].
    ///
    /// Rejected links return an error without changing the router. Allowed
    /// links follow normal matching, guards and exit checks through `go`.
    pub fn dispatch<G, P, R>(
        &self,
        url: &str,
        router: &mut Router<G, P, R>,
        ctx: &G,
    ) -> Result<Outcome, RouteError> {
        // go validates the location before committing any navigation.
        router.go(self.internal(url)?, ctx)
    }
}

/// Handles system Back: pops the current page stack, or reports
/// [`Outcome::Unavailable`] at its root for the host to handle.
///
/// At a stack root this deliberately does not fall back to visit history.
/// Popping records a new visit, so history Back from the root would return to
/// the page just popped and loop. Desktop history keys call [`Router::back`]
/// directly.
pub fn system_back<G, P, R>(router: &mut Router<G, P, R>, ctx: &G) -> Result<Outcome, RouteError> {
    router.pop(ctx)
}

/// Translates Rune key events into router navigation.
///
/// Dedicated `BrowserBack` / `BrowserForward` keys and Alt+Left / Alt+Right
/// traverse visit history through [`Router::back`] and [`Router::forward`],
/// never popping the page stack. On Android, Rune delivers the system Back
/// button as `Key::Escape`; that invokes [`system_back`]. Other keys, including
/// Escape on desktop where overlays and fields may claim it first, return
/// `Ok(None)`. A handled key returns `Ok(Some(outcome))`, including
/// `Unavailable` when no traversal exists so the host can pass it on.
///
/// Call this after application overlays have had a chance to consume Escape.
#[cfg(feature = "rune")]
pub fn handle_key<G, P, R>(
    event: &rune::KeyEvent,
    router: &mut Router<G, P, R>,
    ctx: &G,
) -> Result<Option<Outcome>, RouteError> {
    let only_alt = event.mods.alt
        && !event.mods.cmd
        && !event.mods.ctrl
        && !event.mods.logo
        && !event.mods.shift;
    #[cfg(target_os = "android")]
    if event.key == rune::Key::Escape {
        return system_back(router, ctx).map(Some);
    }
    if event.key == rune::Key::BrowserBack || (only_alt && event.key == rune::Key::Left) {
        return router.back(ctx).map(Some);
    }
    if event.key == rune::Key::BrowserForward || (only_alt && event.key == rune::Key::Right) {
        return router.forward(ctx).map(Some);
    }
    Ok(None)
}

fn invalid(value: &str) -> RouteError {
    RouteError::InvalidLocation(value.to_owned())
}

fn parse_origin(raw: &str) -> Result<String, RouteError> {
    let (scheme, authority) = raw.split_once("://").ok_or_else(|| invalid(raw))?;
    let scheme = normalize_scheme(scheme)
        .filter(|scheme| supported_scheme(scheme))
        .ok_or_else(|| invalid(raw))?;
    let host = match authority.split_once(':') {
        Some((host, port)) => {
            if !port.bytes().all(|b| b.is_ascii_digit()) || !matches!(port.parse::<u16>(), Ok(1..))
            {
                return Err(invalid(raw));
            }
            host
        }
        None => authority,
    };
    if host.len() > 253
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
    {
        return Err(invalid(raw));
    }
    Ok(format!("{scheme}://{authority}"))
}

fn normalize_scheme(raw: &str) -> Option<String> {
    let mut bytes = raw.bytes();
    let first = bytes.next()?;
    if !first.is_ascii_alphabetic()
        || !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    Some(raw.to_ascii_lowercase())
}

fn supported_scheme(scheme: &str) -> bool {
    scheme == "https"
        || !matches!(
            scheme,
            "http"
                | "file"
                | "data"
                | "javascript"
                | "vbscript"
                | "about"
                | "blob"
                | "mailto"
                | "tel"
                | "sms"
                | "ftp"
                | "ws"
                | "wss"
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GuardResult, Route, RouteState, Screen};

    fn routes() -> Vec<Route<(), &'static str>> {
        vec![
            Route::new("/", "home"),
            Route::new("/projects", "projects").child(Route::new(":id", "project")),
            Route::new("/secret", "secret").guard(deny),
            Route::new("/a", "a").child(Route::new("b", "b").child(Route::new("c", "c"))),
            Route::new("/x", "x"),
        ]
    }

    fn deny(_: &(), _: &RouteState) -> GuardResult {
        GuardResult::Deny
    }

    #[test]
    fn deep_link_configuration_requires_exact_app_origins() {
        for origin in [
            "",
            "rune-nav://",
            "rune-nav://user@app",
            "rune-nav://app/path",
            "rune-nav://app?x=1",
            "rune-nav://app#fragment",
            "rune-nav:app",
            "//app",
            "http://example.com",
            "https://example.com/",
            "https://example.com?x=1",
            "https://example.com#fragment",
            "https://user@example.com",
            "https://example.com:bad",
            "https://example.com:0",
            "https://example.com:70000",
            "https://exa mple.com",
            "https://example..com",
            "https://example.com.",
            "javascript://app",
            "file://host",
        ] {
            assert!(
                matches!(
                    DeepLink::new([origin]),
                    Err(RouteError::InvalidLocation(value)) if value.as_str() == origin
                ),
                "origin {origin:?} should be rejected"
            );
        }

        let links = DeepLink::new([
            "rune-nav://app",
            "HTTPS://Nav.Example.COM:8443",
            "custom+app://Open_App",
        ])
        .unwrap();
        assert_eq!(
            links.resolve("rune-nav://app/projects/orbit").unwrap(),
            "/projects/orbit"
        );
        assert_eq!(
            links
                .resolve("https://NAV.EXAMPLE.com:8443/projects?tab=files")
                .unwrap(),
            "/projects?tab=files"
        );
        assert_eq!(
            links.resolve("CUSTOM+APP://open_app/notes").unwrap(),
            "/notes"
        );
        assert!(
            DeepLink::new(Vec::<String>::new())
                .unwrap()
                .origins
                .is_empty()
        );
    }

    #[test]
    fn deep_link_mapping_strips_only_the_allowlisted_origin() {
        let links = DeepLink::new(["rune-nav://app", "https://nav.example.com:8443"]).unwrap();

        assert_eq!(links.resolve("rune-nav://app").unwrap(), "/");
        assert_eq!(links.resolve("rune-nav://app/").unwrap(), "/");
        assert_eq!(
            links.resolve("rune-nav://app?tab=files").unwrap(),
            "/?tab=files"
        );
        assert_eq!(
            links
                .resolve("rune-nav://app/projects/orbit?tab=files")
                .unwrap(),
            "/projects/orbit?tab=files"
        );
        assert_eq!(
            links
                .resolve("RUNE-NAV://APP/projects/a%20b?q=x+y")
                .unwrap(),
            "/projects/a%20b?q=x+y"
        );
        assert_eq!(
            links
                .resolve("https://nav.example.com:8443/notes/2026")
                .unwrap(),
            "/notes/2026"
        );
        assert_eq!(
            links.resolve("rune-nav://app/projects/").unwrap(),
            "/projects/"
        );
    }

    #[test]
    fn deep_link_mapping_rejects_untrusted_and_invalid_locations() {
        let links = DeepLink::new(["rune-nav://app", "https://nav.example.com:8443"]).unwrap();

        for url in [
            "",
            "projects/orbit",
            "//nav.example.com:8443/projects",
            "http://nav.example.com:8443/projects",
            "https://nav.example.com/projects",
            "rune-nav://app.invalid/projects",
            "rune-nav://app-evil/projects",
            "rune-nav://evil.app/projects",
            "rune-nav://app./projects",
            "rune-nav://app:443/projects",
            "rune-nav://evil@app/projects",
            "rune-nav://app@evil/projects",
            "rune-nav://app\\@evil/projects",
            "https://nav.example.com:8443\\@evil.example/projects",
            "rune-nav:///projects",
            "rune-nav://app/projects#fragment",
            "rune-nav://app/projects?x=1#fragment",
            "rune-nav://app/projects?x=%23#fragment",
            "rune-nav://app//projects",
            "rune-nav://app/projects//orbit",
            "rune-nav://app%2Fevil/projects",
            "rune-nav://app/a//b",
            "rune-nav://app/a b",
            "rune-nav://app/%0A",
            "rune-nav://app/%FFFF",
            "rune-nav://app/projects%2",
            "rune-nav://app/projects%ZZ",
            "rune-nav://app/projects?q=%",
            "rune-nav://app/projects?q=%0A",
            "rune-nav://app/projects?q=%FF",
            "rune-nav://app/projects?q=a\\b",
        ] {
            assert!(
                matches!(
                    links.resolve(url),
                    Err(RouteError::InvalidLocation(value)) if value.as_str() == url
                ),
                "URL {url:?} should be rejected"
            );
        }
    }

    #[test]
    fn deep_link_dispatch_uses_router_go_and_preserves_state_on_errors() {
        let links = DeepLink::new(["rune-nav://app", "https://nav.example.com"]).unwrap();
        let mut router = Router::new(routes(), "/", &()).unwrap();

        assert_eq!(
            links
                .dispatch("rune-nav://app/projects/orbit?tab=files", &mut router, &(),)
                .unwrap(),
            Outcome::Ready
        );
        assert_eq!(router.location(), Some("/projects/orbit?tab=files"));
        assert!(router.can_pop());
        let Screen::Page(page, state) = router.screen(&()) else {
            panic!("deep link should resolve to the project page");
        };
        assert_eq!(*page, "project");
        assert_eq!(state.param("id"), Some("orbit"));
        assert_eq!(state.query("tab"), Some("files"));

        let back = router.can_go_back();
        let forward = router.can_go_forward();
        assert!(matches!(
            links.dispatch("rune-nav://app.invalid/projects", &mut router, &()),
            Err(RouteError::InvalidLocation(_))
        ));
        assert_eq!(router.location(), Some("/projects/orbit?tab=files"));
        assert_eq!(router.can_go_back(), back);
        assert_eq!(router.can_go_forward(), forward);

        assert_eq!(
            links
                .dispatch("https://nav.example.com/secret", &mut router, &())
                .unwrap(),
            Outcome::Denied
        );
        assert!(matches!(router.screen(&()), Screen::Denied));

        assert_eq!(
            links
                .dispatch("rune-nav://app/missing", &mut router, &())
                .unwrap(),
            Outcome::NotFound
        );
        assert_eq!(router.location(), Some("/missing"));
    }

    #[test]
    fn system_back_pops_repeatedly_then_leaves_back_to_the_host() {
        let mut router = Router::new(routes(), "/", &()).unwrap();
        router.go("/a/b/c", &()).unwrap();
        assert_eq!(router.location(), Some("/a/b/c"));
        assert!(router.can_pop());

        assert_eq!(system_back(&mut router, &()).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/a/b"));
        assert!(router.can_pop());

        assert_eq!(system_back(&mut router, &()).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/a"));
        assert!(!router.can_pop());

        assert_eq!(system_back(&mut router, &()).unwrap(), Outcome::Unavailable);
        assert_eq!(router.location(), Some("/a"));
        assert_eq!(system_back(&mut router, &()).unwrap(), Outcome::Unavailable);
        assert_eq!(router.location(), Some("/a"));
    }

    #[test]
    fn system_back_at_stack_root_does_not_traverse_history() {
        let mut router = Router::new(routes(), "/", &()).unwrap();
        router.go("/a", &()).unwrap();
        router.go("/x", &()).unwrap();
        assert_eq!(router.location(), Some("/x"));
        assert!(!router.can_pop());
        assert!(router.can_go_back());

        assert_eq!(system_back(&mut router, &()).unwrap(), Outcome::Unavailable);
        assert_eq!(router.location(), Some("/x"));
        assert!(router.can_go_back());

        // Repeated system Back still does not fall into history.
        assert_eq!(system_back(&mut router, &()).unwrap(), Outcome::Unavailable);
        assert_eq!(router.location(), Some("/x"));
        assert_eq!(router.back(&()).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/a"));
    }

    #[cfg(feature = "rune")]
    mod rune_keys {
        use super::*;
        use rune::{Key, KeyEvent, Mods};

        fn event(key: Key) -> KeyEvent {
            KeyEvent {
                key,
                mods: Mods::default(),
            }
        }

        fn alt_event(key: Key) -> KeyEvent {
            KeyEvent {
                key,
                mods: Mods {
                    alt: true,
                    ..Mods::default()
                },
            }
        }

        #[test]
        fn browser_and_alt_keys_traverse_history_without_popping() {
            let mut router = Router::new(routes(), "/", &()).unwrap();
            router.go("/a", &()).unwrap();
            router.go("/a/b/c", &()).unwrap();
            assert!(router.can_pop());

            assert_eq!(
                handle_key(&event(Key::BrowserBack), &mut router, &()).unwrap(),
                Some(Outcome::Ready)
            );
            assert_eq!(router.location(), Some("/a"));
            assert!(!router.can_pop());

            assert_eq!(
                handle_key(&event(Key::BrowserForward), &mut router, &()).unwrap(),
                Some(Outcome::Ready)
            );
            assert_eq!(router.location(), Some("/a/b/c"));
            assert!(router.can_pop());

            assert_eq!(
                handle_key(&alt_event(Key::Left), &mut router, &()).unwrap(),
                Some(Outcome::Ready)
            );
            assert_eq!(router.location(), Some("/a"));

            assert_eq!(
                handle_key(&alt_event(Key::Right), &mut router, &()).unwrap(),
                Some(Outcome::Ready)
            );
            assert_eq!(router.location(), Some("/a/b/c"));
        }

        #[test]
        fn browser_keys_ignore_extra_alt_modifiers_and_unhandled_keys() {
            let mut router = Router::new(routes(), "/", &()).unwrap();
            router.go("/a", &()).unwrap();
            router.go("/x", &()).unwrap();

            assert_eq!(
                handle_key(&event(Key::Left), &mut router, &()).unwrap(),
                None
            );
            let ctrl_alt_left = KeyEvent {
                key: Key::Left,
                mods: Mods {
                    alt: true,
                    ctrl: true,
                    ..Mods::default()
                },
            };
            assert_eq!(handle_key(&ctrl_alt_left, &mut router, &()).unwrap(), None);
            assert_eq!(router.location(), Some("/x"));

            assert_eq!(
                handle_key(&event(Key::BrowserBack), &mut router, &()).unwrap(),
                Some(Outcome::Ready)
            );
            assert_eq!(router.location(), Some("/a"));
            assert_eq!(
                handle_key(&event(Key::BrowserBack), &mut router, &()).unwrap(),
                Some(Outcome::Ready)
            );
            assert_eq!(router.location(), Some("/"));
            assert_eq!(
                handle_key(&event(Key::BrowserBack), &mut router, &()).unwrap(),
                Some(Outcome::Unavailable)
            );
            assert_eq!(router.location(), Some("/"));

            assert_eq!(
                handle_key(&event(Key::Escape), &mut router, &()).unwrap(),
                if cfg!(target_os = "android") {
                    Some(Outcome::Unavailable)
                } else {
                    None
                }
            );
        }

        #[cfg(target_os = "android")]
        #[test]
        fn android_back_key_uses_system_back_not_history() {
            let mut router = Router::new(routes(), "/", &()).unwrap();
            router.go("/a", &()).unwrap();
            router.go("/a/b/c", &()).unwrap();

            assert_eq!(
                handle_key(&event(Key::Escape), &mut router, &()).unwrap(),
                Some(Outcome::Ready)
            );
            assert_eq!(router.location(), Some("/a/b"));
            assert_eq!(
                handle_key(&event(Key::Escape), &mut router, &()).unwrap(),
                Some(Outcome::Ready)
            );
            assert_eq!(router.location(), Some("/a"));
            let history_before = router.can_go_back();
            assert_eq!(
                handle_key(&event(Key::Escape), &mut router, &()).unwrap(),
                Some(Outcome::Unavailable)
            );
            assert_eq!(router.location(), Some("/a"));
            assert_eq!(router.can_go_back(), history_before);
        }
    }
}
