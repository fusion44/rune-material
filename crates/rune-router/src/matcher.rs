//! Route definitions, pattern compilation and location matching.

use std::collections::HashSet;

use percent_encoding::percent_decode_str;

use crate::router::{GuardResult, RouteError};

type GuardFn<G> = fn(&G, &RouteState) -> GuardResult;
type ExitFn<G> = fn(&G, &RouteState) -> bool;

/// A route definition with an attached page value.
///
/// Top-level patterns are absolute paths such as `"/projects"` or `"/"`. Child
/// patterns are relative to their parent, for example a `":id"` child of
/// `"/projects"` matches `"/projects/42"`. A terminal `*name` segment captures
/// the remaining path, which may be empty.
///
/// Guards and exit checks attached to a route apply to that route. Guards are
/// inherited by children and run from the outermost parent to the leaf.
pub struct Route<G, P> {
    pattern: String,
    page: P,
    children: Vec<Self>,
    guard: Option<GuardFn<G>>,
    on_exit: Option<ExitFn<G>>,
}

impl<G, P> Route<G, P> {
    /// Creates a route from a pattern and its page value.
    ///
    /// The pattern is validated when the routes are compiled.
    pub fn new(pattern: &str, page: P) -> Self {
        Self {
            pattern: pattern.to_owned(),
            page,
            children: Vec::new(),
            guard: None,
            on_exit: None,
        }
    }

    /// Adds a child route whose pattern is relative to this route.
    pub fn child(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }

    /// Installs the entry guard checked before this route becomes active.
    pub fn guard(mut self, guard: fn(&G, &RouteState) -> GuardResult) -> Self {
        self.guard = Some(guard);
        self
    }

    /// Installs the exit check for this route. Returning `true` allows leaving.
    pub fn on_exit(mut self, on_exit: fn(&G, &RouteState) -> bool) -> Self {
        self.on_exit = Some(on_exit);
        self
    }
}

/// The resolved location passed to pages, guards and exit checks.
///
/// `location()` is the complete encoded internal location, `path()` is its raw
/// path component, and parameter and query lookups return decoded values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteState {
    location: String,
    path_len: usize,
    params: Vec<(String, String)>,
    query: Vec<(String, String)>,
}

impl RouteState {
    /// Returns the complete encoded location, including any query string.
    pub fn location(&self) -> &str {
        &self.location
    }

    /// Returns the encoded path component of the location, without the query.
    pub fn path(&self) -> &str {
        &self.location[..self.path_len]
    }

    /// Returns a decoded path parameter, or `None` if it is not present.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Returns the first decoded value for a query key, or `None` if absent.
    pub fn query(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// A compiled route collection.
pub(crate) struct Routes<G, P> {
    routes: Vec<CompiledRoute<G, P>>,
}

/// The result of resolving a location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Matched {
    pub(crate) state: RouteState,
    pub(crate) parents: Vec<String>,
    route: Option<usize>,
}

struct CompiledRoute<G, P> {
    pattern: Pattern,
    page: P,
    guards: Vec<GuardFn<G>>,
    on_exit: Option<ExitFn<G>>,
    ancestors: Vec<usize>,
}

#[derive(Clone)]
enum Segment {
    Static(String),
    Param(String),
    Wildcard(String),
}

impl Segment {
    fn kind(&self) -> u8 {
        match self {
            Self::Static(_) => 2,
            Self::Param(_) => 1,
            Self::Wildcard(_) => 0,
        }
    }
}

struct Pattern {
    segments: Vec<Segment>,
    kinds: Vec<u8>,
}

impl Pattern {
    fn matches(&self, location: &[String]) -> bool {
        for (index, segment) in self.segments.iter().enumerate() {
            match segment {
                Segment::Static(expected) if location.get(index) != Some(expected) => return false,
                Segment::Param(_) if index >= location.len() => return false,
                Segment::Wildcard(_) => return true,
                _ => {}
            }
        }
        self.segments.len() == location.len()
    }

    fn captures(&self, location: &[String]) -> Vec<(String, String)> {
        self.segments
            .iter()
            .enumerate()
            .filter_map(|(index, segment)| match segment {
                Segment::Static(_) => None,
                Segment::Param(name) => Some((name.clone(), location[index].clone())),
                Segment::Wildcard(name) => Some((name.clone(), location[index..].join("/"))),
            })
            .collect()
    }
}

#[derive(Hash, PartialEq, Eq)]
enum Shape {
    Static(String),
    Param,
    Wildcard,
}

impl Pattern {
    fn shape(&self) -> Vec<Shape> {
        self.segments
            .iter()
            .map(|segment| match segment {
                Segment::Static(value) => Shape::Static(value.clone()),
                Segment::Param(_) => Shape::Param,
                Segment::Wildcard(_) => Shape::Wildcard,
            })
            .collect()
    }
}

struct Compiler<G, P> {
    routes: Vec<CompiledRoute<G, P>>,
    shapes: HashSet<Vec<Shape>>,
}

impl<G, P> Compiler<G, P> {
    fn compile(
        &mut self,
        route: Route<G, P>,
        is_root: bool,
        parent_pattern: &[Segment],
        parent_guards: &[GuardFn<G>],
        parent_ancestors: &[usize],
    ) -> Result<(), RouteError> {
        let Route {
            pattern: raw_pattern,
            page,
            children,
            guard,
            on_exit,
        } = route;

        let own = parse_pattern(&raw_pattern, is_root)?;
        let mut segments = Vec::with_capacity(parent_pattern.len() + own.len());
        segments.extend(parent_pattern.iter().cloned());
        segments.extend(own);

        if !children.is_empty() && segments.iter().any(|s| matches!(s, Segment::Wildcard(_))) {
            return Err(RouteError::InvalidPattern(raw_pattern));
        }

        {
            let mut names = HashSet::new();
            for segment in &segments {
                match segment {
                    Segment::Param(name) | Segment::Wildcard(name)
                        if !names.insert(name.as_str()) =>
                    {
                        return Err(RouteError::InvalidPattern(display_pattern(&segments)));
                    }
                    _ => {}
                }
            }
        }

        let kinds = segments
            .iter()
            .map(Segment::kind)
            .chain([KIND_END])
            .collect();
        let pattern = Pattern { segments, kinds };
        if !self.shapes.insert(pattern.shape()) {
            return Err(RouteError::InvalidPattern(display_pattern(
                &pattern.segments,
            )));
        }

        let mut guards = parent_guards.to_vec();
        if let Some(guard) = guard {
            guards.push(guard);
        }

        if !children.is_empty() {
            let mut next_ancestors = parent_ancestors.to_vec();
            next_ancestors.push(pattern.segments.len());
            for child in children {
                self.compile(child, false, &pattern.segments, &guards, &next_ancestors)?;
            }
        }
        self.routes.push(CompiledRoute {
            ancestors: parent_ancestors.to_vec(),
            pattern,
            page,
            guards,
            on_exit,
        });
        Ok(())
    }
}

impl<G, P> Routes<G, P> {
    /// Validates and compiles all route definitions.
    pub(crate) fn new(routes: Vec<Route<G, P>>) -> Result<Self, RouteError> {
        let mut compiler = Compiler {
            routes: Vec::new(),
            shapes: HashSet::new(),
        };
        for route in routes {
            compiler.compile(route, true, &[], &[], &[])?;
        }
        // Sort once so navigation stops at the first matching pattern. An exact
        // end outranks an empty catch-all at the same prefix.
        compiler
            .routes
            .sort_unstable_by(|a, b| b.pattern.kinds.cmp(&a.pattern.kinds));
        Ok(Self {
            routes: compiler.routes,
        })
    }

    /// Resolves a location to its best matching route, or an unknown match.
    pub(crate) fn resolve(&self, location: &str) -> Result<Matched, RouteError> {
        let parsed = parse_location(location)?;
        let route = self
            .routes
            .iter()
            .position(|route| route.pattern.matches(&parsed.decoded_segments));
        let (params, parents) = match route {
            Some(index) => {
                let route = &self.routes[index];
                let parents = route
                    .ancestors
                    .iter()
                    .map(|&count| parent_location(&parsed.raw_segments[..count]))
                    .collect();
                (route.pattern.captures(&parsed.decoded_segments), parents)
            }
            None => (Vec::new(), Vec::new()),
        };
        Ok(Matched {
            state: RouteState {
                location: location.to_owned(),
                path_len: parsed.raw_path.len(),
                params,
                query: parsed.query,
            },
            parents,
            route,
        })
    }

    /// Returns the matched page value, or `None` for an unknown location.
    pub(crate) fn page(&self, matched: &Matched) -> Option<&P> {
        matched.route.map(|index| &self.routes[index].page)
    }

    /// Runs inherited entry guards from parent to child, stopping at the first
    /// non-`Allow` result. Unknown locations are allowed.
    pub(crate) fn check(&self, matched: &Matched, ctx: &G) -> GuardResult {
        let Some(index) = matched.route else {
            return GuardResult::Allow;
        };
        for guard in &self.routes[index].guards {
            match guard(ctx, &matched.state) {
                GuardResult::Allow => {}
                result => return result,
            }
        }
        GuardResult::Allow
    }

    /// Runs the matched page's exit check. Unknown locations may always exit.
    pub(crate) fn can_exit(&self, matched: &Matched, ctx: &G) -> bool {
        let Some(index) = matched.route else {
            return true;
        };
        match self.routes[index].on_exit {
            Some(check) => check(ctx, &matched.state),
            None => true,
        }
    }
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn parse_pattern(raw: &str, is_root: bool) -> Result<Vec<Segment>, RouteError> {
    let invalid = || RouteError::InvalidPattern(raw.to_owned());
    if raw.is_empty()
        || raw
            .chars()
            .any(|c| c.is_control() || c == '?' || c == '#' || c == '\\')
    {
        return Err(invalid());
    }

    let body = if is_root {
        raw.strip_prefix('/').ok_or_else(invalid)?
    } else {
        if raw.starts_with('/') {
            return Err(invalid());
        }
        raw
    };

    let mut parts: Vec<&str> = if body.is_empty() {
        if is_root {
            Vec::new()
        } else {
            return Err(invalid());
        }
    } else {
        body.split('/').collect()
    };
    if parts.last().copied() == Some("") {
        parts.pop();
    }
    if parts.iter().any(|part| part.is_empty()) || (parts.is_empty() && !body.is_empty()) {
        return Err(invalid());
    }

    let mut segments = Vec::with_capacity(parts.len());
    for (index, part) in parts.iter().enumerate() {
        if let Some(name) = part.strip_prefix(':') {
            if !valid_name(name) {
                return Err(invalid());
            }
            segments.push(Segment::Param(name.to_owned()));
        } else if let Some(name) = part.strip_prefix('*') {
            if !valid_name(name) || index + 1 != parts.len() {
                return Err(invalid());
            }
            segments.push(Segment::Wildcard(name.to_owned()));
        } else {
            if part.contains(':') || part.contains('*') {
                return Err(invalid());
            }
            let decoded = decode_component(part, false).map_err(|_| invalid())?;
            if decoded.is_empty() {
                return Err(invalid());
            }
            segments.push(Segment::Static(decoded));
        }
    }
    Ok(segments)
}

fn display_pattern(segments: &[Segment]) -> String {
    if segments.is_empty() {
        return "/".to_owned();
    }
    let mut out = String::new();
    for segment in segments {
        out.push('/');
        match segment {
            Segment::Static(value) => out.push_str(value),
            Segment::Param(name) => {
                out.push(':');
                out.push_str(name);
            }
            Segment::Wildcard(name) => {
                out.push('*');
                out.push_str(name);
            }
        }
    }
    out
}

struct ParsedLocation<'a> {
    raw_path: &'a str,
    raw_segments: Vec<&'a str>,
    decoded_segments: Vec<String>,
    query: Vec<(String, String)>,
}

pub(crate) fn validate_location(location: &str) -> Result<(), RouteError> {
    parse_location(location).map(drop)
}

fn parse_location(location: &str) -> Result<ParsedLocation<'_>, RouteError> {
    let invalid = || RouteError::InvalidLocation(location.to_owned());
    if location.is_empty()
        || !location.starts_with('/')
        || location.starts_with("//")
        || location
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '#' || c == '\\')
    {
        return Err(invalid());
    }

    let (raw_path, raw_query) = match location.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (location, None),
    };
    let body = &raw_path[1..];
    let mut parts: Vec<&str> = if body.is_empty() {
        Vec::new()
    } else {
        body.split('/').collect()
    };
    if parts.last().copied() == Some("") {
        parts.pop();
    }
    if parts.iter().any(|part| part.is_empty()) {
        return Err(invalid());
    }

    let mut decoded_segments = Vec::with_capacity(parts.len());
    for part in &parts {
        let decoded = decode_component(part, false).map_err(|_| invalid())?;
        decoded_segments.push(decoded);
    }

    let query = match raw_query {
        Some(query) if !query.is_empty() => parse_query(query).map_err(|_| invalid())?,
        _ => Vec::new(),
    };

    Ok(ParsedLocation {
        raw_path,
        raw_segments: parts,
        decoded_segments,
        query,
    })
}

fn parse_query(query: &str) -> Result<Vec<(String, String)>, ()> {
    let mut pairs = Vec::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode_component(raw_key, true)?;
        let value = decode_component(raw_value, true)?;
        pairs.push((key, value));
    }
    Ok(pairs)
}

fn decode_component(input: &str, plus_as_space: bool) -> Result<String, ()> {
    let replaced;
    let source = if plus_as_space && input.contains('+') {
        replaced = input.replace('+', " ");
        replaced.as_str()
    } else {
        input
    };
    if !valid_percent_encoding(source) {
        return Err(());
    }
    let decoded = percent_decode_str(source).decode_utf8().map_err(|_| ())?;
    let value = decoded.into_owned();
    if value.chars().any(char::is_control) {
        return Err(());
    }
    Ok(value)
}

fn valid_percent_encoding(input: &str) -> bool {
    let bytes = input.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return false;
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    true
}

fn parent_location(raw_segments: &[&str]) -> String {
    if raw_segments.is_empty() {
        return "/".to_owned();
    }
    let mut out = String::new();
    for segment in raw_segments {
        out.push('/');
        out.push_str(segment);
    }
    out
}

const KIND_END: u8 = 3;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::{GuardResult, RouteError};
    use std::cell::RefCell;

    fn invalid_pattern_error(routes: Vec<Route<(), ()>>) -> RouteError {
        match Routes::new(routes) {
            Ok(_) => panic!("expected an invalid pattern error"),
            Err(error) => error,
        }
    }

    #[test]
    fn matches_static_parameters_and_root() {
        let routes = Routes::<(), _>::new(vec![
            Route::new("/", "home"),
            Route::new("/users", "list").child(Route::new(":id", "detail")),
        ])
        .unwrap();

        let home = routes.resolve("/").unwrap();
        assert_eq!(routes.page(&home), Some(&"home"));
        assert!(home.parents.is_empty());
        assert_eq!(home.state.location(), "/");
        assert_eq!(home.state.path(), "/");

        let detail = routes.resolve("/users/42").unwrap();
        assert_eq!(routes.page(&detail), Some(&"detail"));
        assert_eq!(detail.parents, vec!["/users".to_owned()]);
        assert_eq!(detail.state.param("id"), Some("42"));
        assert_eq!(detail.state.param("missing"), None);
        assert_eq!(detail.state.location(), "/users/42");
        assert_eq!(detail.state.path(), "/users/42");

        // A trailing slash addresses the same path.
        let trailing = routes.resolve("/users/42/").unwrap();
        assert_eq!(routes.page(&trailing), Some(&"detail"));
        assert_eq!(trailing.state.param("id"), Some("42"));
    }

    #[test]
    fn decodes_encoded_delimiters_once_after_splitting() {
        let routes = Routes::<(), _>::new(vec![
            Route::new("/items", "list").child(Route::new(":id", "item")),
            Route::new("/files/*path", "files"),
        ])
        .unwrap();

        let location = "/items/a%2Fb%20c?q=hello+world&raw=%2F&flag&n=1&n=2";
        let matched = routes.resolve(location).unwrap();
        assert_eq!(matched.state.param("id"), Some("a/b c"));
        assert_eq!(matched.state.path(), "/items/a%2Fb%20c");
        assert_eq!(matched.state.location(), location);
        assert_eq!(matched.state.query("q"), Some("hello world"));
        assert_eq!(matched.state.query("raw"), Some("/"));
        assert_eq!(matched.state.query("flag"), Some(""));
        assert_eq!(matched.state.query("n"), Some("1"));
        assert_eq!(matched.state.query("missing"), None);

        let wildcard = routes.resolve("/files/one%2Ftwo/three").unwrap();
        assert_eq!(routes.page(&wildcard), Some(&"files"));
        assert_eq!(wildcard.state.param("path"), Some("one/two/three"));
    }

    #[test]
    fn reports_encoded_concrete_parents_root_to_leaf() {
        let routes =
            Routes::<(), _>::new(vec![Route::new("/", "home").child(
                Route::new("teams/:team", "team").child(Route::new("members/:id", "member")),
            )])
            .unwrap();

        let team = routes.resolve("/teams/a%2Fb").unwrap();
        assert_eq!(routes.page(&team), Some(&"team"));
        assert_eq!(team.parents, vec!["/".to_owned()]);

        let member = routes.resolve("/teams/a%2Fb/members/12?tab=roles").unwrap();
        assert_eq!(routes.page(&member), Some(&"member"));
        assert_eq!(member.state.param("team"), Some("a/b"));
        assert_eq!(member.state.param("id"), Some("12"));
        assert_eq!(member.state.query("tab"), Some("roles"));
        assert_eq!(
            member.parents,
            vec!["/".to_owned(), "/teams/a%2Fb".to_owned()]
        );
    }

    #[test]
    fn prefers_static_matches_then_parameters_then_wildcards() {
        let routes = Routes::<(), _>::new(vec![
            Route::new("/*all", "root-wildcard"),
            Route::new("/things/*rest", "wildcard"),
            Route::new("/things/:id", "param"),
            Route::new("/things/new", "static"),
            Route::new("/a/:x/c", "param-parent"),
            Route::new("/a/b/:id", "static-parent"),
            Route::new("/", "home"),
        ])
        .unwrap();

        assert_eq!(
            routes.page(&routes.resolve("/things/new").unwrap()),
            Some(&"static")
        );
        assert_eq!(
            routes.page(&routes.resolve("/things/42").unwrap()),
            Some(&"param")
        );
        let wildcard = routes.resolve("/things/42/edit").unwrap();
        assert_eq!(routes.page(&wildcard), Some(&"wildcard"));
        assert_eq!(wildcard.state.param("rest"), Some("42/edit"));

        let root_wildcard = routes.resolve("/elsewhere/x").unwrap();
        assert_eq!(routes.page(&root_wildcard), Some(&"root-wildcard"));
        assert_eq!(root_wildcard.state.param("all"), Some("elsewhere/x"));

        assert_eq!(routes.page(&routes.resolve("/").unwrap()), Some(&"home"));
        assert_eq!(
            routes.page(&routes.resolve("/a/b/c").unwrap()),
            Some(&"static-parent")
        );
    }

    #[test]
    fn wildcard_can_capture_no_segments() {
        let routes = Routes::<(), _>::new(vec![Route::new("/files/*path", "files")]).unwrap();
        let matched = routes.resolve("/files").unwrap();
        assert_eq!(routes.page(&matched), Some(&"files"));
        assert_eq!(matched.state.param("path"), Some(""));
    }

    #[test]
    fn unknown_locations_are_valid_not_found_matches() {
        let routes = Routes::<(), _>::new(vec![Route::new("/known", "known")]).unwrap();
        let matched = routes.resolve("/missing/a?q=one%20two").unwrap();
        assert_eq!(routes.page(&matched), None);
        assert!(matched.parents.is_empty());
        assert_eq!(matched.state.location(), "/missing/a?q=one%20two");
        assert_eq!(matched.state.path(), "/missing/a");
        assert_eq!(matched.state.query("q"), Some("one two"));
        assert_eq!(matched.state.param("id"), None);
        assert!(matches!(routes.check(&matched, &()), GuardResult::Allow));
        assert!(routes.can_exit(&matched, &()));

        let empty = Routes::<(), ()>::new(Vec::new()).unwrap();
        let matched = empty.resolve("/anything").unwrap();
        assert_eq!(empty.page(&matched), None);
    }

    struct Policy {
        log: RefCell<Vec<&'static str>>,
        outcome: u8,
        allow_exit: bool,
    }

    impl Policy {
        fn new(outcome: u8, allow_exit: bool) -> Self {
            Self {
                log: RefCell::new(Vec::new()),
                outcome,
                allow_exit,
            }
        }
    }

    fn parent_guard(ctx: &Policy, state: &RouteState) -> GuardResult {
        ctx.log.borrow_mut().push("parent");
        assert_eq!(state.param("id"), Some("7"));
        GuardResult::Allow
    }

    fn child_guard(ctx: &Policy, _: &RouteState) -> GuardResult {
        ctx.log.borrow_mut().push("child");
        match ctx.outcome {
            0 => GuardResult::Allow,
            1 => GuardResult::Redirect("/login".into()),
            _ => GuardResult::Pending,
        }
    }

    #[test]
    fn runs_inherited_guards_parent_to_leaf_and_stops() {
        let routes = Routes::new(vec![
            Route::new("/orgs/:org", "org")
                .guard(|ctx: &Policy, _| {
                    ctx.log.borrow_mut().push("org");
                    GuardResult::Allow
                })
                .child(
                    Route::new("members/:id", "member")
                        .guard(parent_guard)
                        .child(Route::new("settings", "settings").guard(child_guard)),
                ),
        ])
        .unwrap();
        let matched = routes.resolve("/orgs/acme/members/7/settings").unwrap();

        let allowed = Policy::new(0, true);
        assert!(matches!(
            routes.check(&matched, &allowed),
            GuardResult::Allow
        ));
        assert_eq!(*allowed.log.borrow(), vec!["org", "parent", "child"]);

        let redirected = Policy::new(1, true);
        assert!(matches!(
            &routes.check(&matched, &redirected),
            GuardResult::Redirect(to) if to.as_str() == "/login"
        ));
        assert_eq!(*redirected.log.borrow(), vec!["org", "parent", "child"]);

        let pending = Policy::new(2, true);
        assert!(matches!(
            routes.check(&matched, &pending),
            GuardResult::Pending
        ));
        assert_eq!(*pending.log.borrow(), vec!["org", "parent", "child"]);
    }

    #[test]
    fn parent_guard_stops_before_child_guard() {
        let routes = Routes::new(vec![
            Route::new("/protected", "protected")
                .guard(|ctx: &Policy, _| {
                    ctx.log.borrow_mut().push("parent");
                    if ctx.outcome == 1 {
                        GuardResult::Deny
                    } else {
                        GuardResult::Allow
                    }
                })
                .child(Route::new("child", "child").guard(|ctx: &Policy, _| {
                    ctx.log.borrow_mut().push("child");
                    GuardResult::Allow
                })),
        ])
        .unwrap();
        let matched = routes.resolve("/protected/child").unwrap();
        let ctx = Policy::new(1, true);
        assert!(matches!(routes.check(&matched, &ctx), GuardResult::Deny));
        assert_eq!(*ctx.log.borrow(), vec!["parent"]);
    }

    #[test]
    fn checks_exit_only_for_the_matched_page() {
        let routes = Routes::new(vec![
            Route::new("/parent", "parent")
                .on_exit(|ctx: &Policy, _| {
                    ctx.log.borrow_mut().push("parent-exit");
                    ctx.allow_exit
                })
                .child(Route::new("child", "child").on_exit(|ctx: &Policy, state| {
                    ctx.log.borrow_mut().push("child-exit");
                    assert_eq!(state.query("x"), Some("1"));
                    ctx.allow_exit
                })),
        ])
        .unwrap();
        let child = routes.resolve("/parent/child?x=1").unwrap();
        let ctx = Policy::new(0, true);
        assert!(routes.can_exit(&child, &ctx));
        assert_eq!(*ctx.log.borrow(), vec!["child-exit"]);

        let parent = routes.resolve("/parent").unwrap();
        let ctx = Policy::new(0, false);
        assert!(!routes.can_exit(&parent, &ctx));
        assert_eq!(*ctx.log.borrow(), vec!["parent-exit"]);
    }

    #[test]
    fn exit_check_receives_matched_route_state() {
        let routes = Routes::new(vec![Route::new("/items/:id", "item").on_exit(
            |ctx: &Policy, state| {
                ctx.log.borrow_mut().push("exit");
                state.param("id") == Some("9") && state.query("allow") == Some("yes")
            },
        )])
        .unwrap();
        let matched = routes.resolve("/items/9?allow=yes").unwrap();
        let ctx = Policy::new(0, false);
        assert!(routes.can_exit(&matched, &ctx));
        assert_eq!(*ctx.log.borrow(), vec!["exit"]);
    }

    #[test]
    fn rejects_invalid_patterns() {
        for pattern in [
            "",
            "relative",
            "//host",
            "/a//b",
            "/:",
            "/*",
            "/:id/:id",
            "/items/:1",
            "/items/name:rest",
            "/items/*rest/x",
            "/items/name*rest",
            "/items?query=1",
            "/items#fragment",
            "/items/%ZZ",
            "/items/%2",
        ] {
            let error = invalid_pattern_error(vec![Route::<(), ()>::new(pattern, ())]);
            assert!(
                matches!(&error, RouteError::InvalidPattern(value) if value.as_str() == pattern),
                "pattern {pattern:?} should be invalid"
            );
        }
    }

    #[test]
    fn rejects_invalid_child_patterns_and_ambiguity() {
        let errors = [
            invalid_pattern_error(vec![
                Route::new("/parent", ()).child(Route::new("/absolute", ())),
            ]),
            invalid_pattern_error(vec![
                Route::new("/*rest", ()).child(Route::new("child", ())),
            ]),
            invalid_pattern_error(vec![
                Route::new("/parent/:id", ()).child(Route::new(":id", ())),
            ]),
            invalid_pattern_error(vec![
                Route::new("/a", ()),
                Route::new("/a/:first", ()),
                Route::new("/a/:second", ()),
            ]),
            invalid_pattern_error(vec![
                Route::new("/a", ()).child(Route::new("b", ())),
                Route::new("/a/b", ()),
            ]),
            invalid_pattern_error(vec![
                Route::new("/a", ())
                    .child(Route::new("b", ()))
                    .child(Route::new("b", ())),
            ]),
        ];
        for error in errors {
            assert!(matches!(error, RouteError::InvalidPattern(_)));
        }
    }

    #[test]
    fn rejects_invalid_locations() {
        let routes = Routes::<(), _>::new(vec![
            Route::new("/ok", "ok"),
            Route::new("/items/:id", "item"),
        ])
        .unwrap();
        for location in [
            "",
            "ok",
            "https://example.com/ok",
            "//example.com/ok",
            "/ok#fragment",
            "/ok%2",
            "/ok%ZZ",
            "/a//b",
            "/ok with space",
            "/ok?q=%",
            "/ok?q=%ZZ",
            "/ok?q=%0A",
            "/ok\\path",
        ] {
            let error = match routes.resolve(location) {
                Ok(_) => panic!("location {location:?} should be invalid"),
                Err(error) => error,
            };
            assert!(
                matches!(&error, RouteError::InvalidLocation(value) if value.as_str() == location),
                "location error should name {location:?}"
            );
        }
    }
}
