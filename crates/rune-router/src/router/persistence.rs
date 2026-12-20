//! Versioned persistence for committed router history.
//!
//! Snapshots store only visit stacks and the active cursor. Credentials,
//! pending or blocked intents, remembered login destinations and pop results
//! are application state and are never serialized. Restoration validates the
//! complete snapshot, including entry guards and redirect chains, before it
//! mutates the router.

use serde_json::Value;

use super::{Display, Outcome, Resolution, RouteError, Router};
use crate::history::{Action, History};
use crate::matcher::Matched;

const VERSION: u64 = 1;
const MAX_SNAPSHOT_BYTES: usize = 512 * 1024;
const MAX_VISITS: usize = 1024;
const MAX_STACK_DEPTH: usize = 128;
const MAX_TOTAL_LOCATIONS: usize = 8192;

struct ParsedSnapshot {
    visits: Vec<Vec<String>>,
    cursor: usize,
}

enum RestoredActive {
    Empty,
    Allowed {
        matched: Matched,
        redirected: bool,
        login_return: Option<String>,
    },
    Denied(Matched),
    Pending(Matched),
}

/// A validated restoration waiting to be applied to its router.
pub(crate) struct PreparedRestore {
    visits: Vec<Vec<String>>,
    cursor: usize,
    active: RestoredActive,
}

fn invalid_state() -> RouteError {
    RouteError::InvalidState
}

fn parse_snapshot(data: &str) -> Result<ParsedSnapshot, RouteError> {
    if data.len() > MAX_SNAPSHOT_BYTES {
        return Err(invalid_state());
    }
    let value: Value = serde_json::from_str(data).map_err(|_| invalid_state())?;
    let object = value.as_object().ok_or_else(invalid_state)?;
    if object.len() != 3 {
        return Err(invalid_state());
    }
    let version = object
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(invalid_state)?;
    if version != VERSION {
        return Err(invalid_state());
    }
    let cursor = object
        .get("cursor")
        .and_then(Value::as_u64)
        .ok_or_else(invalid_state)?;
    let cursor = usize::try_from(cursor).map_err(|_| invalid_state())?;
    let entries = object
        .get("visits")
        .and_then(Value::as_array)
        .ok_or_else(invalid_state)?;
    if entries.len() > MAX_VISITS {
        return Err(invalid_state());
    }
    let mut total = 0usize;
    let mut visits = Vec::with_capacity(entries.len());
    for entry in entries {
        let stack = entry.as_array().ok_or_else(invalid_state)?;
        if stack.is_empty() || stack.len() > MAX_STACK_DEPTH {
            return Err(invalid_state());
        }
        total = total
            .checked_add(stack.len())
            .filter(|total| *total <= MAX_TOTAL_LOCATIONS)
            .ok_or_else(invalid_state)?;
        let mut locations = Vec::with_capacity(stack.len());
        for location in stack {
            let location = location.as_str().ok_or_else(invalid_state)?;
            locations.push(location.to_owned());
        }
        visits.push(locations);
    }
    if visits.is_empty() {
        if cursor != 0 {
            return Err(invalid_state());
        }
    } else if cursor >= visits.len() {
        return Err(invalid_state());
    }
    Ok(ParsedSnapshot { visits, cursor })
}

impl<G, P, R> Router<G, P, R> {
    /// Serialize committed visit stacks and cursor as versioned JSON.
    ///
    /// Returns `InvalidState` rather than producing a snapshot too large to
    /// restore (512 KiB, 1024 visits, 128 pages per visit, 8192 pages total).
    pub fn snapshot(&self) -> Result<String, RouteError> {
        let stacks = self.history.stacks();
        if stacks.len() > MAX_VISITS {
            return Err(invalid_state());
        }
        let mut total = 0;
        let mut out = format!(
            r#"{{"version":{VERSION},"cursor":{},"visits":["#,
            self.history.cursor()
        )
        .into_bytes();
        for (index, stack) in stacks.enumerate() {
            total += stack.len();
            if stack.len() > MAX_STACK_DEPTH || total > MAX_TOTAL_LOCATIONS {
                return Err(invalid_state());
            }
            if index != 0 {
                out.push(b',');
            }
            serde_json::to_writer(&mut out, &stack).map_err(|_| invalid_state())?;
            if out.len() + 2 > MAX_SNAPSHOT_BYTES {
                return Err(invalid_state());
            }
        }
        out.extend_from_slice(b"]}");
        String::from_utf8(out).map_err(|_| invalid_state())
    }

    /// Restore committed history after validating and guard-checking it atomically.
    pub fn restore(&mut self, data: &str, ctx: &G) -> Result<Outcome, RouteError> {
        let prepared = self.prepare_restore(data, ctx)?;
        Ok(self.apply_restore(prepared))
    }

    /// Validate a snapshot and stage its guard-checked restoration without mutating.
    pub(crate) fn prepare_restore(
        &self,
        data: &str,
        ctx: &G,
    ) -> Result<PreparedRestore, RouteError> {
        let parsed = parse_snapshot(data)?;
        let mut active = RestoredActive::Empty;
        for (visit_index, stack) in parsed.visits.iter().enumerate() {
            for (location_index, location) in stack.iter().enumerate() {
                let resolution = self.resolve_stored(location, ctx)?;
                if visit_index == parsed.cursor && location_index + 1 == stack.len() {
                    active = match resolution {
                        Resolution::Allowed {
                            matched,
                            redirected,
                            login_return,
                        } => RestoredActive::Allowed {
                            matched,
                            redirected,
                            login_return,
                        },
                        Resolution::Denied => {
                            RestoredActive::Denied(self.resolve_restored(location)?)
                        }
                        Resolution::Pending => {
                            RestoredActive::Pending(self.resolve_restored(location)?)
                        }
                    };
                }
            }
        }
        Ok(PreparedRestore {
            visits: parsed.visits,
            cursor: parsed.cursor,
            active,
        })
    }

    /// Apply a previously validated restoration and return its active outcome.
    pub(crate) fn apply_restore(&mut self, prepared: PreparedRestore) -> Outcome {
        let PreparedRestore {
            visits,
            cursor,
            active,
        } = prepared;
        self.clear_transient();
        self.clear_direction();
        self.history = History::from_stacks(visits, cursor);
        match active {
            RestoredActive::Empty => {
                self.current = None;
                Outcome::Unavailable
            }
            RestoredActive::Allowed {
                matched,
                redirected,
                login_return,
            } => {
                if redirected {
                    self.history
                        .commit(Action::Replace, Vec::new(), matched.state.location());
                }
                self.login_return = login_return;
                let known = self.routes.page(&matched).is_some();
                self.current = Some(matched);
                if known {
                    Outcome::Ready
                } else {
                    Outcome::NotFound
                }
            }
            RestoredActive::Denied(matched) => {
                self.current = Some(matched);
                self.display = Display::Denied;
                Outcome::Denied
            }
            RestoredActive::Pending(matched) => {
                self.current = Some(matched);
                self.display = Display::Pending;
                Outcome::Pending
            }
        }
    }

    fn resolve_stored(&self, location: &str, ctx: &G) -> Result<Resolution, RouteError> {
        match self.resolve_location(location, ctx) {
            Err(RouteError::InvalidLocation(bad)) if bad.as_str() == location => {
                Err(invalid_state())
            }
            result => result,
        }
    }

    fn resolve_restored(&self, location: &str) -> Result<Matched, RouteError> {
        self.routes.resolve(location).map_err(|_| invalid_state())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matcher::{Route, RouteState};
    use crate::router::{GuardResult, NavigationDirection, Screen};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Session {
        Loading,
        Guest,
        User,
        Admin,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Ctx {
        session: Session,
        block_exit: bool,
    }

    type Pages = &'static str;

    fn ctx(session: Session) -> Ctx {
        Ctx {
            session,
            block_exit: false,
        }
    }

    fn protected_guard(ctx: &Ctx, _: &RouteState) -> GuardResult {
        match ctx.session {
            Session::Loading => GuardResult::Pending,
            Session::Guest => GuardResult::Login("/login".into()),
            Session::User | Session::Admin => GuardResult::Allow,
        }
    }

    fn admin_guard(ctx: &Ctx, _: &RouteState) -> GuardResult {
        match ctx.session {
            Session::Loading => GuardResult::Pending,
            Session::Guest => GuardResult::Login("/login".into()),
            Session::User => GuardResult::Deny,
            Session::Admin => GuardResult::Allow,
        }
    }

    fn login_guard(ctx: &Ctx, _: &RouteState) -> GuardResult {
        match ctx.session {
            Session::User | Session::Admin => GuardResult::Redirect("/".into()),
            _ => GuardResult::Allow,
        }
    }

    fn exit_veto(ctx: &Ctx, _: &RouteState) -> bool {
        !ctx.block_exit
    }

    fn loop_redirect(_: &Ctx, state: &RouteState) -> GuardResult {
        match state.path() {
            "/a" => GuardResult::Redirect("/b".into()),
            "/b" => GuardResult::Redirect("/a".into()),
            "/external" => GuardResult::Redirect("https://example.com/".into()),
            _ => GuardResult::Allow,
        }
    }

    fn routes() -> Vec<Route<Ctx, Pages>> {
        vec![
            Route::new("/", "home"),
            Route::new("/login", "login").guard(login_guard),
            Route::new("/settings", "settings")
                .guard(protected_guard)
                .on_exit(exit_veto),
            Route::new("/admin", "admin")
                .guard(protected_guard)
                .child(Route::new("users", "users").guard(admin_guard)),
            Route::new("/a", "a"),
            Route::new("/b", "b"),
            Route::new("/external", "external"),
        ]
    }

    fn snapshot_json(visits: &[Vec<&str>], cursor: usize) -> String {
        let mut out = format!("{{\"version\":{VERSION},\"cursor\":{cursor},\"visits\":[");
        for (index, stack) in visits.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push('[');
            for (position, location) in stack.iter().enumerate() {
                if position > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(location).unwrap());
            }
            out.push(']');
        }
        out.push_str("]}");
        out
    }

    fn page<'a>(router: &'a Router<Ctx, Pages>, ctx: &Ctx) -> Option<(&'a str, &'a RouteState)> {
        match router.screen(ctx) {
            Screen::Page(page, state) => Some((*page, state)),
            _ => None,
        }
    }

    #[test]
    fn snapshot_restores_visits_and_traversal() {
        let state = ctx(Session::User);
        let mut source = Router::new(routes(), "/", &state).unwrap();
        assert_eq!(source.push("/a?tab=1", &state).unwrap(), Outcome::Ready);
        assert_eq!(source.push("/b", &state).unwrap(), Outcome::Ready);
        assert_eq!(source.back(&state).unwrap(), Outcome::Ready);
        let saved = source.snapshot().unwrap();

        let mut restored = Router::new(routes(), "/b", &state).unwrap();
        assert_eq!(restored.push("/a", &state).unwrap(), Outcome::Ready);
        assert_eq!(restored.restore(&saved, &state).unwrap(), Outcome::Ready);
        assert_eq!(restored.location(), Some("/a?tab=1"));
        assert!(restored.can_go_back());
        assert!(restored.can_go_forward());
        assert!(restored.can_pop());

        assert_eq!(restored.back(&state).unwrap(), Outcome::Ready);
        assert_eq!(restored.location(), Some("/"));
        assert!(restored.can_go_forward());
        assert_eq!(restored.forward(&state).unwrap(), Outcome::Ready);
        assert_eq!(restored.location(), Some("/a?tab=1"));
        let (rendered, route) = page(&restored, &state).unwrap();
        assert_eq!(rendered, "a");
        assert_eq!(route.query("tab"), Some("1"));

        assert_eq!(restored.forward(&state).unwrap(), Outcome::Ready);
        assert_eq!(restored.location(), Some("/b"));
        assert_eq!(restored.pop(&state).unwrap(), Outcome::Ready);
        assert_eq!(restored.location(), Some("/a?tab=1"));
        assert_eq!(restored.pop(&state).unwrap(), Outcome::Ready);
        assert_eq!(restored.location(), Some("/"));
        assert!(!restored.can_pop());
    }

    #[test]
    fn snapshot_stores_only_committed_history_and_cursor() {
        let mut state = ctx(Session::Guest);
        let mut router = Router::new(routes(), "/", &state).unwrap();
        assert_eq!(router.push("/settings", &state).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/login"));
        assert_eq!(router.login_return.as_deref(), Some("/settings"));

        state.session = Session::Loading;
        assert_eq!(router.go("/admin/users", &state).unwrap(), Outcome::Pending);
        let saved = router.snapshot().unwrap();
        assert_eq!(saved, snapshot_json(&[vec!["/"], vec!["/", "/login"]], 1));
        assert!(!saved.contains("settings"));
        assert!(!saved.contains("admin"));

        let guest = ctx(Session::Guest);
        let mut restored = Router::new(routes(), "/a", &guest).unwrap();
        assert_eq!(restored.restore(&saved, &guest).unwrap(), Outcome::Ready);
        assert_eq!(restored.location(), Some("/login"));
        assert_eq!(restored.login_return, None);
        assert_eq!(restored.refresh(&guest).unwrap(), Outcome::Ready);
        assert_eq!(restored.location(), Some("/login"));
    }

    #[test]
    fn snapshot_omits_results_intents_and_blocked_exits() {
        let state = ctx(Session::User);
        let mut saved_router: Router<Ctx, Pages, String> =
            Router::new_with_results(routes(), "/settings", &state).unwrap();
        assert_eq!(
            saved_router.push("/settings", &state).unwrap(),
            Outcome::Ready
        );
        let saved = saved_router.snapshot().unwrap();

        let mut blocked = state;
        blocked.block_exit = true;
        assert_eq!(
            saved_router.pop_with("secret".into(), &blocked).unwrap(),
            Outcome::Blocked
        );
        assert!(saved_router.has_blocked_exit());
        let blocked_snapshot = saved_router.snapshot().unwrap();
        assert_eq!(blocked_snapshot, saved);
        assert!(!blocked_snapshot.contains("secret"));

        let mut restored: Router<Ctx, Pages, String> =
            Router::new_with_results(routes(), "/settings", &state).unwrap();
        assert_eq!(restored.push("/a", &state).unwrap(), Outcome::Ready);
        assert_eq!(
            restored.pop_with("stale".into(), &state).unwrap(),
            Outcome::Ready
        );
        assert_eq!(
            restored.restore(&blocked_snapshot, &state).unwrap(),
            Outcome::Ready
        );
        assert!(!restored.has_blocked_exit());
        assert_eq!(restored.take_result(), None);
        assert_eq!(restored.location(), Some("/settings"));
    }

    #[test]
    fn restore_rechecks_active_guards_and_redirects() {
        let user = ctx(Session::User);
        let mut source = Router::new(routes(), "/settings", &user).unwrap();
        assert_eq!(source.push("/a", &user).unwrap(), Outcome::Ready);
        assert_eq!(source.back(&user).unwrap(), Outcome::Ready);
        let saved = source.snapshot().unwrap();

        let guest = ctx(Session::Guest);
        let mut redirected = Router::new(routes(), "/b", &guest).unwrap();
        assert_eq!(redirected.restore(&saved, &guest).unwrap(), Outcome::Ready);
        assert_eq!(redirected.location(), Some("/login"));
        assert_eq!(redirected.login_return.as_deref(), Some("/settings"));
        assert!(!redirected.can_go_back());
        assert!(!redirected.can_go_forward());
        assert!(matches!(page(&redirected, &guest), Some(("login", _))));

        let loading = ctx(Session::Loading);
        let mut pending = Router::new(routes(), "/b", &loading).unwrap();
        assert_eq!(pending.restore(&saved, &loading).unwrap(), Outcome::Pending);
        assert_eq!(pending.location(), Some("/settings"));
        assert!(matches!(pending.screen(&loading), Screen::Pending));
        assert!(pending.can_go_forward());
        assert_eq!(pending.refresh(&loading).unwrap(), Outcome::Pending);
        assert_eq!(pending.refresh(&user).unwrap(), Outcome::Ready);
        assert_eq!(pending.location(), Some("/settings"));
        assert!(pending.can_go_forward());
        assert_eq!(page(&pending, &user).unwrap().0, "settings");

        let login = snapshot_json(&[vec!["/", "/login"]], 0);
        let mut signed_in = Router::new(routes(), "/a", &user).unwrap();
        assert_eq!(signed_in.restore(&login, &user).unwrap(), Outcome::Ready);
        assert_eq!(signed_in.location(), Some("/"));
        assert_eq!(signed_in.login_return, None);
        assert_eq!(page(&signed_in, &user).unwrap().0, "home");

        let missing = snapshot_json(&[vec!["/missing"]], 0);
        assert_eq!(
            signed_in.restore(&missing, &user).unwrap(),
            Outcome::NotFound
        );
        assert_eq!(signed_in.location(), Some("/missing"));
        assert!(matches!(signed_in.screen(&user), Screen::NotFound(_)));

        let admin = snapshot_json(&[vec!["/admin", "/admin/users"]], 0);
        let mut denied = Router::new(routes(), "/a", &user).unwrap();
        assert_eq!(denied.restore(&admin, &user).unwrap(), Outcome::Denied);
        assert_eq!(denied.location(), Some("/admin/users"));
        assert!(matches!(denied.screen(&user), Screen::Denied));
        assert!(denied.can_pop());
        let admin_ctx = ctx(Session::Admin);
        assert_eq!(denied.refresh(&admin_ctx).unwrap(), Outcome::Ready);
        assert_eq!(denied.location(), Some("/admin/users"));
        assert_eq!(page(&denied, &admin_ctx).unwrap().0, "users");
    }

    #[test]
    fn restore_rejects_redirect_errors_atomically() {
        let state = ctx(Session::User);
        let mut router = Router::new_with_redirect(routes(), "/", loop_redirect, &state).unwrap();
        assert_eq!(router.push("/", &state).unwrap(), Outcome::Ready);
        let before = router.snapshot().unwrap();
        assert_eq!(before, snapshot_json(&[vec!["/"], vec!["/", "/"]], 1));
        assert!(router.can_go_back());
        assert!(router.can_pop());

        let looped = snapshot_json(&[vec!["/a"]], 0);
        assert_eq!(
            router.restore(&looped, &state),
            Err(RouteError::RedirectLoop)
        );
        let inactive_loop = snapshot_json(&[vec!["/"], vec!["/a"]], 0);
        assert_eq!(
            router.restore(&inactive_loop, &state),
            Err(RouteError::RedirectLoop)
        );
        let external = snapshot_json(&[vec!["/"], vec!["/external"]], 0);
        assert_eq!(
            router.restore(&external, &state),
            Err(RouteError::InvalidLocation("https://example.com/".into()))
        );

        assert_eq!(router.snapshot().unwrap(), before);
        assert_eq!(router.location(), Some("/"));
        assert!(router.can_go_back());
        assert!(router.can_pop());
        assert_eq!(page(&router, &state).unwrap().0, "home");
    }

    #[test]
    fn empty_history_snapshots_and_restores() {
        let loading = ctx(Session::Loading);
        let router = Router::new(routes(), "/settings", &loading).unwrap();
        let empty = router.snapshot().unwrap();
        assert_eq!(empty, snapshot_json(&[], 0));
        assert_eq!(empty, r#"{"version":1,"cursor":0,"visits":[]}"#);

        let user = ctx(Session::User);
        let mut target = Router::new(routes(), "/", &user).unwrap();
        assert_eq!(target.go("/a", &user).unwrap(), Outcome::Ready);
        assert!(target.can_go_back());
        assert_eq!(target.restore(&empty, &user).unwrap(), Outcome::Unavailable);
        assert_eq!(target.location(), None);
        assert!(!target.can_go_back());
        assert!(!target.can_go_forward());
        assert!(!target.can_pop());
        assert!(matches!(target.screen(&user), Screen::Denied));
        assert_eq!(target.snapshot().unwrap(), empty);
    }

    #[test]
    fn staged_restore_prepares_without_mutation() {
        let state = ctx(Session::User);
        let mut router = Router::new(routes(), "/a", &state).unwrap();
        let saved = snapshot_json(&[vec!["/b"]], 0);
        let prepared = router.prepare_restore(&saved, &state).unwrap();
        assert_eq!(router.location(), Some("/a"));
        assert_eq!(router.snapshot().unwrap(), snapshot_json(&[vec!["/a"]], 0));

        assert_eq!(
            router.prepare_restore("{", &state).err(),
            Some(RouteError::InvalidState)
        );
        assert_eq!(
            router
                .prepare_restore(&snapshot_json(&[vec!["/a"]], 1), &state)
                .err(),
            Some(RouteError::InvalidState)
        );
        assert_eq!(router.location(), Some("/a"));

        assert_eq!(router.apply_restore(prepared), Outcome::Ready);
        assert_eq!(router.location(), Some("/b"));
    }

    #[test]
    fn snapshot_refuses_history_that_cannot_round_trip() {
        let user = ctx(Session::User);
        let mut router = Router::new(routes(), "/", &user).unwrap();
        for _ in 0..MAX_STACK_DEPTH {
            router.push("/a", &user).unwrap();
        }
        assert_eq!(router.snapshot(), Err(RouteError::InvalidState));
        assert_eq!(router.location(), Some("/a"));
        assert!(router.can_pop());
    }

    #[test]
    fn malformed_snapshots_are_rejected_atomically() {
        let state = ctx(Session::User);
        let mut router = Router::new(routes(), "/", &state).unwrap();
        assert_eq!(router.push("/a", &state).unwrap(), Outcome::Ready);
        let before = router.snapshot().unwrap();

        let too_many = snapshot_json(&vec![vec!["/"]; MAX_VISITS + 1], 0);
        let deep_stack = vec!["/"; MAX_STACK_DEPTH + 1];
        let deep = snapshot_json(&[deep_stack], 0);
        let oversized = format!(
            "{}{}",
            snapshot_json(&[], 0),
            " ".repeat(MAX_SNAPSHOT_BYTES)
        );

        let cases = vec![
            String::new(),
            "not json".into(),
            "[]".into(),
            "{}".into(),
            "{\"version\":1,\"cursor\":0,\"visits\":[]".into(),
            format!("{}x", snapshot_json(&[], 0)),
            "{\"version\":1,\"cursor\":0,\"visits\":[],\"extra\":true}".into(),
            "{\"version\":2,\"cursor\":0,\"visits\":[]}".into(),
            "{\"version\":\"1\",\"cursor\":0,\"visits\":[]}".into(),
            "{\"version\":1.0,\"cursor\":0,\"visits\":[]}".into(),
            "{\"cursor\":0,\"visits\":[]}".into(),
            "{\"version\":1,\"visits\":[]}".into(),
            "{\"version\":1,\"cursor\":0}".into(),
            "{\"version\":1,\"cursor\":-1,\"visits\":[]}".into(),
            "{\"version\":1,\"cursor\":1.0,\"visits\":[]}".into(),
            "{\"version\":1,\"cursor\":\"0\",\"visits\":[]}".into(),
            "{\"version\":1,\"cursor\":1,\"visits\":[]}".into(),
            snapshot_json(&[vec!["/"]], 1),
            "{\"version\":1,\"cursor\":0,\"visits\":[\"/\"]}".into(),
            snapshot_json(&[vec![]], 0),
            "{\"version\":1,\"cursor\":0,\"visits\":[[1]]}".into(),
            snapshot_json(&[vec!["relative"]], 0),
            snapshot_json(&[vec![""]], 0),
            snapshot_json(&[vec!["//host"]], 0),
            snapshot_json(&[vec!["/a b"]], 0),
            snapshot_json(&[vec!["https://example.com/"]], 0),
            snapshot_json(&[vec!["/a#frag"]], 0),
            snapshot_json(&[vec!["/a%ZZ"]], 0),
            snapshot_json(&[vec!["/a\\b"]], 0),
            too_many,
            deep,
            oversized,
        ];

        for (index, bad) in cases.iter().enumerate() {
            assert_eq!(
                router.restore(bad, &state),
                Err(RouteError::InvalidState),
                "case {index}: {bad:?}"
            );
            assert_eq!(router.location(), Some("/a"), "case {index}");
            assert!(router.can_go_back(), "case {index}");
            assert!(router.can_pop(), "case {index}");
            assert_eq!(router.snapshot().unwrap(), before, "case {index}");
        }
    }

    #[test]
    fn restore_issues_fresh_distinct_page_identities_and_no_direction() {
        let state = ctx(Session::User);
        let mut source = Router::new(routes(), "/a", &state).unwrap();
        let old_root = source.page_id().unwrap();
        assert_eq!(source.push("/b", &state).unwrap(), Outcome::Ready);
        let old_leaf = source.page_id().unwrap();
        let saved = source.snapshot().unwrap();

        let mut target = Router::new(routes(), "/a", &state).unwrap();
        assert_eq!(target.push("/b", &state).unwrap(), Outcome::Ready);
        assert_eq!(target.direction(), NavigationDirection::Forward);
        let live_before = target.page_id().unwrap();
        assert_eq!(target.restore(&saved, &state).unwrap(), Outcome::Ready);
        let restored_leaf = target.page_id().unwrap();
        assert_ne!(restored_leaf, old_leaf);
        assert_ne!(restored_leaf, live_before);
        assert_eq!(target.direction(), NavigationDirection::None);

        assert_eq!(target.back(&state).unwrap(), Outcome::Ready);
        let restored_root = target.page_id().unwrap();
        assert_ne!(restored_root, old_root);
        assert_ne!(restored_root, restored_leaf);
        assert_eq!(target.direction(), NavigationDirection::Reverse);
        assert_eq!(target.forward(&state).unwrap(), Outcome::Ready);
        assert_eq!(target.page_id(), Some(restored_leaf));
        assert_eq!(target.direction(), NavigationDirection::Forward);
        assert_eq!(target.pop(&state).unwrap(), Outcome::Ready);
        let restored_parent = target.page_id().unwrap();
        assert_ne!(restored_parent, restored_leaf);
        assert_ne!(restored_parent, restored_root);
        assert_eq!(target.direction(), NavigationDirection::Reverse);

        assert_eq!(target.restore(&saved, &state).unwrap(), Outcome::Ready);
        assert_ne!(target.page_id(), Some(restored_leaf));
        assert_eq!(target.direction(), NavigationDirection::None);
    }

    #[test]
    fn restore_does_not_conflate_equal_locations() {
        let state = ctx(Session::User);
        let equal = snapshot_json(&[vec!["/a"], vec!["/a"]], 1);
        let mut router = Router::new(routes(), "/b", &state).unwrap();
        assert_eq!(router.restore(&equal, &state).unwrap(), Outcome::Ready);
        assert_eq!(router.direction(), NavigationDirection::None);
        let second = router.page_id().unwrap();
        assert_eq!(router.back(&state).unwrap(), Outcome::Ready);
        let first = router.page_id().unwrap();
        assert_ne!(first, second);
        assert_eq!(router.direction(), NavigationDirection::Reverse);
        assert_eq!(router.forward(&state).unwrap(), Outcome::Ready);
        assert_eq!(router.page_id(), Some(second));
        assert_eq!(router.direction(), NavigationDirection::Forward);

        let duplicate_stack = snapshot_json(&[vec!["/a", "/a"]], 0);
        assert_eq!(
            router.restore(&duplicate_stack, &state).unwrap(),
            Outcome::Ready
        );
        let leaf = router.page_id().unwrap();
        assert_eq!(router.pop(&state).unwrap(), Outcome::Ready);
        let parent = router.page_id().unwrap();
        assert_ne!(leaf, parent);
    }
}
