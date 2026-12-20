//! Router state machine, access decisions and navigation history policy.

pub(crate) mod persistence;

use std::fmt;

pub use crate::history::PageId;
use crate::history::{Action, History};
use crate::matcher::{Matched, Route, RouteState, Routes};

/// Direction of the last committed page transition.
///
/// Material navigation can use this to select forward, reverse or replacement
/// motion. Pass-through states such as pending, denied or blocked navigation
/// report [`NavigationDirection::None`] so they do not animate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NavigationDirection {
    /// No animated transition: initial load, reset, restoration, branch
    /// activation or access revocation.
    #[default]
    None,
    /// Moving forward through `go`, `push` or `forward`.
    Forward,
    /// Moving back through `pop` or `back`.
    Reverse,
    /// Replacing the top page, including guard redirects.
    Replace,
}

/// Maximum number of guard redirects followed for one navigation.
const MAX_REDIRECTS: usize = 32;

/// Result of a synchronous navigation guard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuardResult {
    /// The destination may be shown.
    Allow,
    /// Redirect to this internal location without remembering the destination.
    Redirect(String),
    /// Redirect to this internal location and remember the original destination.
    Login(String),
    /// The destination is forbidden.
    Deny,
    /// Permission is not available yet; the exact navigation is retried by `refresh`.
    Pending,
}

/// Error produced by routing, matching or guard resolution.
#[derive(Debug, PartialEq, Eq)]
pub enum RouteError {
    /// A configured route pattern is invalid.
    InvalidPattern(String),
    /// A navigation location is invalid or external.
    InvalidLocation(String),
    /// Invalid branch configuration or an incompatible navigation snapshot.
    InvalidState,
    /// Guard redirects formed a cycle or exceeded the redirect limit.
    RedirectLoop,
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPattern(pattern) => write!(f, "invalid route pattern: {pattern}"),
            Self::InvalidLocation(location) => write!(f, "invalid location: {location}"),
            Self::InvalidState => write!(f, "invalid navigation state"),
            Self::RedirectLoop => write!(f, "redirect loop"),
        }
    }
}

impl std::error::Error for RouteError {}

/// Result of a navigation operation or active refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A page was selected.
    Ready,
    /// The destination is valid but has no matching route.
    NotFound,
    /// A guard denied the destination.
    Denied,
    /// A guard needs more state; the exact intent can be retried with `refresh`.
    Pending,
    /// The current page's exit guard vetoed an ordinary departure.
    Blocked,
    /// A traversal or refresh has no available intent to perform.
    Unavailable,
}

/// Read-only material rendered for the current router state.
pub enum Screen<'a, P> {
    /// Render the selected page. Callers should treat the screen as borrowed for one view.
    Page(&'a P, &'a RouteState),
    /// Render a not-found view for the matched location.
    NotFound(&'a RouteState),
    /// Render a forbidden view without exposing stale page content.
    Denied,
    /// Render a loading/pending view without exposing stale page content.
    Pending,
}

/// Owns routes, committed history, guard policy and pending/login state.
pub struct Router<G, P, R = ()> {
    routes: Routes<G, P>,
    history: History,
    current: Option<Matched>,
    global_redirect: Option<fn(&G, &RouteState) -> GuardResult>,
    display: Display,
    direction: NavigationDirection,
    pending: Option<Intent<String>>,
    blocked_exit: Option<Intent<String>>,
    pending_result: Option<R>,
    blocked_result: Option<R>,
    result: Option<R>,
    pending_bypass_exit: bool,
    login_return: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Display {
    Current,
    Denied,
    Pending,
}

// Borrow a request for immediate navigation; retain its data only while suspended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Intent<L> {
    Navigate(Action, L),
    Traverse(Action),
    Resume(L),
    Recheck,
}

impl<L> Intent<L> {
    fn map<T>(self, f: impl FnOnce(L) -> T) -> Intent<T> {
        match self {
            Self::Navigate(action, location) => Intent::Navigate(action, f(location)),
            Self::Traverse(action) => Intent::Traverse(action),
            Self::Resume(fallback) => Intent::Resume(f(fallback)),
            Self::Recheck => Intent::Recheck,
        }
    }
}

impl Intent<String> {
    fn borrowed(&self) -> Intent<&str> {
        match self {
            Self::Navigate(action, location) => Intent::Navigate(*action, location.as_str()),
            Self::Traverse(action) => Intent::Traverse(*action),
            Self::Resume(fallback) => Intent::Resume(fallback.as_str()),
            Self::Recheck => Intent::Recheck,
        }
    }
}

enum Resolution {
    Allowed {
        matched: Matched,
        redirected: bool,
        login_return: Option<String>,
    },
    Denied,
    Pending,
}

impl<G, P> Router<G, P, ()> {
    /// Construct a router and resolve `initial` immediately.
    pub fn new(routes: Vec<Route<G, P>>, initial: &str, ctx: &G) -> Result<Self, RouteError> {
        Self::initialize(routes, None, initial, ctx)
    }

    /// Construct a router with a global redirect policy applied before route guards.
    pub fn new_with_redirect(
        routes: Vec<Route<G, P>>,
        initial: &str,
        redirect: fn(&G, &RouteState) -> GuardResult,
        ctx: &G,
    ) -> Result<Self, RouteError> {
        Self::initialize(routes, Some(redirect), initial, ctx)
    }
}

impl<G, P, R> Router<G, P, R> {
    /// Construct a router with an explicit navigation result type and resolve `initial`.
    pub fn new_with_results(
        routes: Vec<Route<G, P>>,
        initial: &str,
        ctx: &G,
    ) -> Result<Self, RouteError> {
        Self::initialize(routes, None, initial, ctx)
    }

    fn initialize(
        routes: Vec<Route<G, P>>,
        global_redirect: Option<fn(&G, &RouteState) -> GuardResult>,
        initial: &str,
        ctx: &G,
    ) -> Result<Self, RouteError> {
        let routes = Routes::new(routes)?;
        let mut router = Self {
            routes,
            history: History::default(),
            current: None,
            global_redirect,
            display: Display::Current,
            direction: NavigationDirection::None,
            pending: None,
            blocked_exit: None,
            pending_result: None,
            blocked_result: None,
            result: None,
            pending_bypass_exit: false,
            login_return: None,
        };
        router.go(initial, ctx)?;
        Ok(router)
    }

    /// Visit `location` with its configured parent-to-leaf page stack.
    pub fn go(
        &mut self,
        location: impl crate::Destination,
        ctx: &G,
    ) -> Result<Outcome, RouteError> {
        let destination = location.location();
        self.execute(Intent::Navigate(Action::Go, destination.as_ref()), ctx)
    }

    /// Push one page for `location`, preserving the current page stack.
    pub fn push(
        &mut self,
        location: impl crate::Destination,
        ctx: &G,
    ) -> Result<Outcome, RouteError> {
        let destination = location.location();
        self.execute(Intent::Navigate(Action::Push, destination.as_ref()), ctx)
    }

    /// Replace the top page of the current stack with `location`.
    pub fn replace(
        &mut self,
        location: impl crate::Destination,
        ctx: &G,
    ) -> Result<Outcome, RouteError> {
        let destination = location.location();
        self.execute(Intent::Navigate(Action::Replace, destination.as_ref()), ctx)
    }

    /// Discard stacks, history, pending intent and remembered login destinations.
    pub fn reset(
        &mut self,
        location: impl crate::Destination,
        ctx: &G,
    ) -> Result<Outcome, RouteError> {
        let destination = location.location();
        self.execute(Intent::Navigate(Action::Reset, destination.as_ref()), ctx)
    }

    /// Visit the stack below the top page. The root cannot be popped.
    pub fn pop(&mut self, ctx: &G) -> Result<Outcome, RouteError> {
        self.execute(Intent::Traverse(Action::Pop), ctx)
    }

    /// Pop one page and retain `result` until the pop actually commits.
    pub fn pop_with(&mut self, result: R, ctx: &G) -> Result<Outcome, RouteError> {
        let mut payload = Some(result);
        self.execute_inner(Intent::Traverse(Action::Pop), &mut payload, false, ctx)
    }

    /// Take the result of the last successful `pop_with`, if it is ready.
    pub fn take_result(&mut self) -> Option<R> {
        self.result.take()
    }

    /// Restore the previous visited stack.
    pub fn back(&mut self, ctx: &G) -> Result<Outcome, RouteError> {
        self.execute(Intent::Traverse(Action::Back), ctx)
    }

    /// Restore the next visited stack.
    pub fn forward(&mut self, ctx: &G) -> Result<Outcome, RouteError> {
        self.execute(Intent::Traverse(Action::Forward), ctx)
    }

    /// Resolve the remembered login destination, or replace the login entry with `fallback`.
    pub fn resume_or(
        &mut self,
        fallback: impl crate::Destination,
        ctx: &G,
    ) -> Result<Outcome, RouteError> {
        let destination = fallback.location();
        self.execute(Intent::Resume(destination.as_ref()), ctx)
    }

    /// Retry pending navigation or recheck the active destination without an exit veto.
    pub fn refresh(&mut self, ctx: &G) -> Result<Outcome, RouteError> {
        let pending = self.pending.take();
        let mut payload = self.pending_result.take();
        let bypass_exit = std::mem::take(&mut self.pending_bypass_exit);
        let intent = match &pending {
            Some(pending) => pending.borrowed(),
            None => Intent::Recheck,
        };
        let result = self.execute_inner(intent, &mut payload, bypass_exit, ctx);
        if result.is_err() {
            self.pending = pending;
            self.pending_result = payload;
            self.pending_bypass_exit = bypass_exit;
        }
        result
    }

    /// Whether an exit veto currently holds a resumable blocked navigation.
    pub fn has_blocked_exit(&self) -> bool {
        self.blocked_exit.is_some()
    }

    /// Retry the blocked navigation, bypassing the exit veto once and rechecking entry guards.
    pub fn confirm_exit(&mut self, ctx: &G) -> Result<Outcome, RouteError> {
        let Some(intent) = self.blocked_exit.take() else {
            return Ok(Outcome::Unavailable);
        };
        let mut payload = self.blocked_result.take();
        let result = {
            let borrowed = intent.borrowed();
            self.execute_inner(borrowed, &mut payload, true, ctx)
        };
        if result.is_err() {
            self.blocked_exit = Some(intent);
            self.blocked_result = payload;
        }
        result
    }

    /// Discard a blocked exit without departing.
    pub fn cancel_exit(&mut self) {
        self.blocked_exit = None;
        self.blocked_result = None;
    }

    /// Whether the current visit has a page below the top.
    pub fn can_pop(&self) -> bool {
        self.history.target(Action::Pop).is_some()
    }

    /// Whether a previous visit is available.
    pub fn can_go_back(&self) -> bool {
        self.history.target(Action::Back).is_some()
    }

    /// Whether a forward visit is available.
    pub fn can_go_forward(&self) -> bool {
        self.history.target(Action::Forward).is_some()
    }

    /// The committed location, if any. Pending or denied initial loads have none.
    pub fn location(&self) -> Option<&str> {
        self.current
            .as_ref()
            .map(|matched| matched.state.location())
    }

    /// Stable identity of the active committed page, if any.
    ///
    /// The identity belongs to the current stack node: `pop`, `back` and
    /// `forward` restore the identity of the node they activate, while
    /// duplicate locations, `replace`, `reset` and restoration of a snapshot
    /// receive fresh identities.
    pub fn page_id(&self) -> Option<PageId> {
        self.current.as_ref()?;
        self.history.current_id()
    }

    /// Direction of the last committed page transition.
    pub fn direction(&self) -> NavigationDirection {
        self.direction
    }

    pub(crate) fn clear_direction(&mut self) {
        self.direction = NavigationDirection::None;
    }

    /// Recheck a branch as it becomes active without animating its page.
    pub(crate) fn activate(&mut self, ctx: &G) -> Result<Outcome, RouteError> {
        let outcome = self.refresh(ctx);
        if outcome.is_ok() {
            self.clear_direction();
        }
        outcome
    }

    fn clear_transient(&mut self) {
        self.pending = None;
        self.blocked_exit = None;
        self.pending_result = None;
        self.blocked_result = None;
        self.result = None;
        self.pending_bypass_exit = false;
        self.display = Display::Current;
        self.login_return = None;
    }

    /// Render the current screen, rechecking guards without mutating router state.
    pub fn screen<'a>(&'a self, ctx: &G) -> Screen<'a, P> {
        match self.display {
            Display::Denied => return Screen::Denied,
            Display::Pending => return Screen::Pending,
            Display::Current => {}
        }
        let Some(current) = self.current.as_ref() else {
            return Screen::Denied;
        };
        match self.check_guards(current, ctx) {
            GuardResult::Allow => match self.routes.page(current) {
                Some(page) => Screen::Page(page, &current.state),
                None => Screen::NotFound(&current.state),
            },
            GuardResult::Pending => Screen::Pending,
            GuardResult::Redirect(_) | GuardResult::Login(_) | GuardResult::Deny => Screen::Denied,
        }
    }

    fn execute(&mut self, intent: Intent<&str>, ctx: &G) -> Result<Outcome, RouteError> {
        let mut payload = None;
        self.execute_inner(intent, &mut payload, false, ctx)
    }

    fn execute_inner(
        &mut self,
        intent: Intent<&str>,
        payload: &mut Option<R>,
        bypass_exit: bool,
        ctx: &G,
    ) -> Result<Outcome, RouteError> {
        let (mut action, target) = match intent {
            Intent::Navigate(action, target) => (action, target),
            Intent::Traverse(action) => {
                let Some(target) = self.history.target(action) else {
                    self.clear_direction();
                    return Ok(Outcome::Unavailable);
                };
                (action, target)
            }
            Intent::Resume(fallback) => (
                Action::Replace,
                self.login_return.as_deref().unwrap_or(fallback),
            ),
            Intent::Recheck => {
                let Some(target) = self.location() else {
                    return Ok(Outcome::Unavailable);
                };
                (Action::Replace, target)
            }
        };
        let mut resolution = self.resolve_location(target, ctx)?;
        if let Intent::Resume(fallback) = intent {
            let unavailable = match &resolution {
                Resolution::Denied => true,
                Resolution::Allowed { matched, .. } => self.routes.page(matched).is_none(),
                Resolution::Pending => false,
            };
            if unavailable && target != fallback {
                resolution = self.resolve_location(fallback, ctx)?;
            }
        }

        let initial = self.current.is_none();
        let revoked = self
            .current
            .as_ref()
            .is_some_and(|current| !matches!(self.check_guards(current, ctx), GuardResult::Allow));
        self.cancel_exit();
        self.result = None;
        // Resolution errors above are atomic. Logout, once accepted, must drop
        // private history even if its destination is still waiting for access.
        if action == Action::Reset {
            self.history.clear();
            self.current = None;
            self.login_return = None;
        }
        self.pending = None;
        self.pending_result = None;
        self.pending_bypass_exit = false;
        match resolution {
            Resolution::Pending => {
                self.pending = Some(intent.map(str::to_owned));
                self.pending_result = payload.take();
                self.pending_bypass_exit = bypass_exit;
                self.display = Display::Pending;
                self.clear_direction();
                Ok(Outcome::Pending)
            }
            Resolution::Denied => {
                if matches!(intent, Intent::Resume(_)) {
                    self.login_return = None;
                }
                if self.current.is_none() {
                    self.pending = Some(intent.map(str::to_owned));
                }
                self.display = Display::Denied;
                self.clear_direction();
                Ok(Outcome::Denied)
            }
            Resolution::Allowed {
                mut matched,
                redirected,
                login_return,
            } => {
                self.display = Display::Current;
                let recheck = matches!(intent, Intent::Recheck);
                if !recheck
                    && action != Action::Reset
                    && !bypass_exit
                    && !self.current_can_exit(ctx)
                {
                    self.blocked_exit = Some(intent.map(str::to_owned));
                    self.blocked_result = payload.take();
                    self.clear_direction();
                    return Ok(Outcome::Blocked);
                }
                if redirected && matches!(intent, Intent::Traverse(_)) {
                    // The saved stack belongs to the original target, not its redirect.
                    action = Action::Go;
                }
                if !recheck || redirected {
                    let direction = if initial || revoked || action == Action::Reset || recheck {
                        NavigationDirection::None
                    } else if redirected {
                        NavigationDirection::Replace
                    } else {
                        match action {
                            Action::Go | Action::Push | Action::Forward => {
                                NavigationDirection::Forward
                            }
                            Action::Pop | Action::Back => NavigationDirection::Reverse,
                            Action::Replace => NavigationDirection::Replace,
                            Action::Reset => NavigationDirection::None,
                        }
                    };
                    self.history.commit(
                        action,
                        std::mem::take(&mut matched.parents),
                        matched.state.location(),
                    );
                    self.direction = direction;
                }
                if login_return.is_some() || matches!(intent, Intent::Resume(_)) {
                    self.login_return = login_return;
                }
                let actual_pop = matches!(intent, Intent::Traverse(Action::Pop)) && !redirected;
                let known = self.routes.page(&matched).is_some();
                self.current = Some(matched);
                if actual_pop {
                    self.result = payload.take();
                }
                Ok(if known {
                    Outcome::Ready
                } else {
                    Outcome::NotFound
                })
            }
        }
    }

    pub(crate) fn current_can_exit(&self, ctx: &G) -> bool {
        let Some(current) = self.current.as_ref() else {
            return true;
        };
        // Expiry or role revocation must never be trapped behind an unsaved-change veto.
        if !matches!(self.check_guards(current, ctx), GuardResult::Allow) {
            return true;
        }
        self.routes.can_exit(current, ctx)
    }

    fn check_guards(&self, matched: &Matched, ctx: &G) -> GuardResult {
        if let Some(policy) = self.global_redirect {
            match policy(ctx, &matched.state) {
                GuardResult::Allow => {}
                other => return other,
            }
        }
        self.routes.check(matched, ctx)
    }

    fn resolve_location(&self, location: &str, ctx: &G) -> Result<Resolution, RouteError> {
        let mut redirects = Vec::<String>::new();
        let mut remember = false;
        loop {
            let target = redirects.last().map(String::as_str).unwrap_or(location);
            let matched = self.routes.resolve(target)?;
            let next = match self.check_guards(&matched, ctx) {
                GuardResult::Allow => {
                    return Ok(Resolution::Allowed {
                        matched,
                        redirected: !redirects.is_empty(),
                        login_return: remember.then(|| location.to_owned()),
                    });
                }
                GuardResult::Deny => return Ok(Resolution::Denied),
                GuardResult::Pending => return Ok(Resolution::Pending),
                GuardResult::Redirect(next) => next,
                GuardResult::Login(next) => {
                    remember = true;
                    next
                }
            };
            if redirects.len() == MAX_REDIRECTS || next == location || redirects.contains(&next) {
                return Err(RouteError::RedirectLoop);
            }
            redirects.push(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn loop_redirect(_: &Ctx, state: &RouteState) -> GuardResult {
        match state.path() {
            "/a" => GuardResult::Redirect("/b".into()),
            "/b" => GuardResult::Redirect("/a".into()),
            "/external" => GuardResult::Redirect("https://example.com/".into()),
            _ => GuardResult::Allow,
        }
    }

    fn page_info<'a>(
        router: &'a Router<Ctx, Pages>,
        ctx: &Ctx,
    ) -> Option<(&'a str, &'a RouteState)> {
        match router.screen(ctx) {
            Screen::Page(page, state) => Some((*page, state)),
            _ => None,
        }
    }

    #[test]
    fn initial_pending_has_no_committed_location_and_refreshes() {
        let mut ctx = ctx(Session::Loading);
        let mut router = Router::new(routes(), "/settings?tab=1", &ctx).unwrap();
        assert!(matches!(router.screen(&ctx), Screen::Pending));
        assert_eq!(router.location(), None);
        assert_eq!(router.refresh(&ctx).unwrap(), Outcome::Pending);
        assert_eq!(router.location(), None);

        ctx.session = Session::User;
        assert_eq!(router.refresh(&ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/settings?tab=1"));
        let (page, state) = page_info(&router, &ctx).unwrap();
        assert_eq!(page, "settings");
        assert_eq!(state.query("tab"), Some("1"));
    }

    #[test]
    fn initial_denied_and_inherited_guard_order() {
        let user = ctx(Session::User);
        let router = Router::new(routes(), "/admin/users", &user).unwrap();
        assert!(matches!(router.screen(&user), Screen::Denied));
        assert_eq!(router.location(), None);

        let guest = ctx(Session::Guest);
        let router = Router::new(routes(), "/admin/users", &guest).unwrap();
        assert_eq!(router.location(), Some("/login"));
        assert_eq!(router.login_return.as_deref(), Some("/admin/users"));
        assert!(matches!(page_info(&router, &guest), Some(("login", _))));
    }

    #[test]
    fn login_resume_restores_query_and_replaces_login_entry() {
        let mut ctx = ctx(Session::Guest);
        let mut router = Router::new(routes(), "/", &ctx).unwrap();
        assert_eq!(
            router.push("/settings?tab=2", &ctx).unwrap(),
            Outcome::Ready
        );
        assert_eq!(router.location(), Some("/login"));
        assert_eq!(router.login_return.as_deref(), Some("/settings?tab=2"));

        ctx.session = Session::User;
        assert_eq!(router.resume_or("/", &ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/settings?tab=2"));
        let (page, state) = page_info(&router, &ctx).unwrap();
        assert_eq!(page, "settings");
        assert_eq!(state.query("tab"), Some("2"));
        assert_eq!(router.login_return, None);
        assert_eq!(router.back(&ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/"));
    }

    #[test]
    fn resume_uses_fallback_when_intended_is_denied() {
        let mut ctx = ctx(Session::Guest);
        let mut router = Router::new(routes(), "/", &ctx).unwrap();
        assert_eq!(router.go("/admin/users", &ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/login"));

        ctx.session = Session::User;
        assert_eq!(router.resume_or("/", &ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/"));
        assert_eq!(router.login_return, None);
        assert!(matches!(page_info(&router, &ctx), Some(("home", _))));
    }

    #[test]
    fn denied_navigation_keeps_history_and_conceals_content() {
        let ctx = ctx(Session::User);
        let mut router = Router::new(routes(), "/", &ctx).unwrap();
        assert_eq!(router.push("/admin/users", &ctx).unwrap(), Outcome::Denied);
        assert_eq!(router.location(), Some("/"));
        assert!(matches!(router.screen(&ctx), Screen::Denied));
        assert!(!router.can_go_back());
    }

    #[test]
    fn pending_navigation_retries_exact_location_and_hides_old_page() {
        let mut ctx = ctx(Session::User);
        let mut router = Router::new(routes(), "/", &ctx).unwrap();
        ctx.session = Session::Loading;
        assert_eq!(
            router.go("/settings?tab=7", &ctx).unwrap(),
            Outcome::Pending
        );
        assert_eq!(router.location(), Some("/"));
        assert!(matches!(router.screen(&ctx), Screen::Pending));

        ctx.session = Session::User;
        assert_eq!(router.refresh(&ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/settings?tab=7"));
        let (_, state) = page_info(&router, &ctx).unwrap();
        assert_eq!(state.query("tab"), Some("7"));
    }

    #[test]
    fn exit_veto_blocks_ordinary_departure_but_refresh_revocation_redirects() {
        let mut ctx = ctx(Session::User);
        let mut router = Router::new(routes(), "/settings", &ctx).unwrap();
        ctx.block_exit = true;
        assert_eq!(router.go("/", &ctx).unwrap(), Outcome::Blocked);
        assert_eq!(router.location(), Some("/settings"));
        assert!(matches!(page_info(&router, &ctx), Some(("settings", _))));

        ctx.session = Session::Guest;
        assert!(matches!(router.screen(&ctx), Screen::Denied));
        assert_eq!(router.location(), Some("/settings"));
        assert_eq!(router.refresh(&ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/login"));
        assert_eq!(router.login_return.as_deref(), Some("/settings"));

        ctx.session = Session::User;
        assert_eq!(router.resume_or("/", &ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/settings"));
    }

    #[test]
    fn revocation_overrides_unsaved_exit_veto() {
        let mut ctx = ctx(Session::User);
        let mut router = Router::new(routes(), "/settings", &ctx).unwrap();
        ctx.block_exit = true;
        ctx.session = Session::Guest;
        assert_eq!(router.go("/", &ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/"));
    }

    #[test]
    fn screen_rechecks_active_guards_without_mutation() {
        let mut ctx = ctx(Session::Admin);
        let mut router = Router::new(routes(), "/admin/users", &ctx).unwrap();
        assert!(matches!(page_info(&router, &ctx), Some(("users", _))));

        ctx.session = Session::User;
        assert!(matches!(router.screen(&ctx), Screen::Denied));
        assert_eq!(router.location(), Some("/admin/users"));
        ctx.session = Session::Loading;
        assert!(matches!(router.screen(&ctx), Screen::Pending));
        ctx.session = Session::User;
        assert_eq!(router.refresh(&ctx).unwrap(), Outcome::Denied);
        assert!(matches!(router.screen(&ctx), Screen::Denied));
    }

    #[test]
    fn traversal_redirect_does_not_restore_target_snapshot() {
        let mut ctx = ctx(Session::User);
        let mut router = Router::new(routes(), "/settings", &ctx).unwrap();
        assert_eq!(router.push("/", &ctx).unwrap(), Outcome::Ready);
        assert!(router.can_go_back());

        ctx.session = Session::Guest;
        assert_eq!(router.back(&ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/login"));
        assert!(matches!(page_info(&router, &ctx), Some(("login", _))));
        assert!(!router.can_go_forward());
        assert_eq!(router.login_return.as_deref(), Some("/settings"));
    }

    #[test]
    fn traversal_guards_preserve_history_when_pending() {
        let mut ctx = ctx(Session::User);
        let mut router = Router::new(routes(), "/settings", &ctx).unwrap();
        assert_eq!(router.push("/", &ctx).unwrap(), Outcome::Ready);

        ctx.session = Session::Loading;
        assert_eq!(router.back(&ctx).unwrap(), Outcome::Pending);
        assert_eq!(router.location(), Some("/"));
        assert!(router.can_go_back());

        assert_eq!(router.refresh(&ctx).unwrap(), Outcome::Pending);
        assert_eq!(router.location(), Some("/"));

        ctx.session = Session::User;
        assert_eq!(router.refresh(&ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/settings"));
    }

    #[test]
    fn blocked_traversal_leaves_cursor_intact() {
        let mut ctx = ctx(Session::User);
        let mut router = Router::new(routes(), "/", &ctx).unwrap();
        assert_eq!(router.go("/settings", &ctx).unwrap(), Outcome::Ready);
        assert!(router.can_go_back());
        ctx.block_exit = true;
        assert_eq!(router.back(&ctx).unwrap(), Outcome::Blocked);
        assert_eq!(router.location(), Some("/settings"));
        assert!(router.can_go_back());

        ctx.block_exit = false;
        assert_eq!(router.back(&ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/"));
        assert_eq!(router.forward(&ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/settings"));
    }

    #[test]
    fn unavailable_traversal_reports_unavailable() {
        let ctx = ctx(Session::User);
        let mut router = Router::new(routes(), "/", &ctx).unwrap();
        assert_eq!(router.pop(&ctx).unwrap(), Outcome::Unavailable);
        assert_eq!(router.back(&ctx).unwrap(), Outcome::Unavailable);
        assert_eq!(router.forward(&ctx).unwrap(), Outcome::Unavailable);
        assert_eq!(router.location(), Some("/"));
    }

    #[test]
    fn redirect_loop_and_external_redirect_errors_do_not_mutate_history() {
        let ctx = ctx(Session::User);
        let mut router = Router::new_with_redirect(routes(), "/", loop_redirect, &ctx).unwrap();
        assert_eq!(router.go("/a", &ctx), Err(RouteError::RedirectLoop));
        assert_eq!(router.location(), Some("/"));
        assert!(matches!(page_info(&router, &ctx), Some(("home", _))));

        assert!(matches!(
            router.go("/external", &ctx),
            Err(RouteError::InvalidLocation(_))
        ));
        assert_eq!(router.location(), Some("/"));
        assert!(matches!(
            Router::new_with_redirect(routes(), "/a", loop_redirect, &ctx),
            Err(RouteError::RedirectLoop)
        ));
        assert!(matches!(
            Router::new(routes(), "relative", &ctx),
            Err(RouteError::InvalidLocation(_))
        ));
    }

    #[test]
    fn reset_discards_history_pending_and_login_return() {
        let loading = ctx(Session::Loading);
        let ctx = ctx(Session::Guest);
        let mut router = Router::new(routes(), "/", &ctx).unwrap();
        assert_eq!(router.go("/settings", &ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.login_return.as_deref(), Some("/settings"));
        assert_eq!(router.push("/login", &ctx).unwrap(), Outcome::Ready);
        assert!(router.can_go_back());

        assert_eq!(router.go("/settings", &loading).unwrap(), Outcome::Pending);
        assert_eq!(router.reset("/", &ctx).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/"));
        assert_eq!(router.login_return, None);
        assert_eq!(router.pending, None);
        assert!(!router.can_go_back());
        assert!(!router.can_go_forward());
    }

    struct MoveOnly(&'static str);

    #[test]
    fn navigation_accepts_owned_destinations_and_explicit_result_type() {
        let user = ctx(Session::User);
        let mut router: Router<Ctx, Pages, MoveOnly> =
            Router::new_with_results(routes(), "/", &user).unwrap();
        assert_eq!(router.go(String::from("/a"), &user), Ok(Outcome::Ready));
        assert_eq!(router.push("/b", &user), Ok(Outcome::Ready));
        assert_eq!(
            router.replace(String::from("/a"), &user),
            Ok(Outcome::Ready)
        );
        assert_eq!(router.location(), Some("/a"));
        assert_eq!(router.reset(String::from("/b"), &user), Ok(Outcome::Ready));
        assert_eq!(router.location(), Some("/b"));
        assert_eq!(router.push(String::from("/a"), &user), Ok(Outcome::Ready));
        assert_eq!(router.pop_with(MoveOnly("done"), &user), Ok(Outcome::Ready));
        assert_eq!(router.location(), Some("/b"));
        let result = router.take_result().unwrap();
        assert_eq!(result.0, "done");
        assert!(router.take_result().is_none());

        let mut guest = ctx(Session::Guest);
        let mut router: Router<Ctx, Pages, MoveOnly> =
            Router::new_with_results(routes(), "/", &guest).unwrap();
        assert_eq!(
            router.go(String::from("/settings"), &guest),
            Ok(Outcome::Ready)
        );
        assert_eq!(router.location(), Some("/login"));
        guest.session = Session::User;
        assert_eq!(
            router.resume_or(String::from("/"), &guest),
            Ok(Outcome::Ready)
        );
        assert_eq!(router.location(), Some("/settings"));
    }

    #[test]
    fn initially_denied_route_retries_on_refresh_but_ordinary_denial_does_not() {
        let mut user = ctx(Session::User);
        let mut router = Router::new(routes(), "/admin/users", &user).unwrap();
        assert_eq!(router.location(), None);
        assert!(matches!(router.screen(&user), Screen::Denied));
        assert_eq!(router.refresh(&user).unwrap(), Outcome::Denied);
        assert_eq!(router.location(), None);
        user.session = Session::Admin;
        assert_eq!(router.refresh(&user).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/admin/users"));
        assert!(matches!(page_info(&router, &user), Some(("users", _))));

        let user = ctx(Session::User);
        let mut router = Router::new(routes(), "/a", &user).unwrap();
        assert_eq!(router.push("/admin/users", &user).unwrap(), Outcome::Denied);
        assert_eq!(router.location(), Some("/a"));
        assert_eq!(router.refresh(&user).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/a"));
    }

    #[test]
    fn blocked_exit_confirmation_supersedes_cancels_and_rechecks_guards() {
        let mut user = ctx(Session::User);
        let mut router = Router::new(routes(), "/settings", &user).unwrap();
        user.block_exit = true;
        assert_eq!(router.go("/a", &user), Ok(Outcome::Blocked));
        assert!(router.has_blocked_exit());
        assert_eq!(router.location(), Some("/settings"));
        assert_eq!(router.go("/b", &user), Ok(Outcome::Blocked));
        assert_eq!(router.confirm_exit(&user), Ok(Outcome::Ready));
        assert_eq!(router.location(), Some("/b"));
        assert!(!router.has_blocked_exit());
        assert_eq!(router.confirm_exit(&user), Ok(Outcome::Unavailable));

        let mut user = ctx(Session::User);
        let mut router = Router::new(routes(), "/settings", &user).unwrap();
        user.block_exit = true;
        assert_eq!(router.go("/a", &user), Ok(Outcome::Blocked));
        router.cancel_exit();
        assert!(!router.has_blocked_exit());
        assert_eq!(router.location(), Some("/settings"));

        let mut user = ctx(Session::User);
        let mut router = Router::new(routes(), "/settings", &user).unwrap();
        user.block_exit = true;
        assert_eq!(router.go("/admin", &user), Ok(Outcome::Blocked));
        user.session = Session::Guest;
        assert_eq!(router.confirm_exit(&user), Ok(Outcome::Ready));
        assert_eq!(router.location(), Some("/login"));
        assert_eq!(router.login_return.as_deref(), Some("/admin"));
        assert!(!router.has_blocked_exit());
    }

    #[test]
    fn pop_with_result_delivers_only_on_actual_pop() {
        let mut user = ctx(Session::User);
        let mut router: Router<Ctx, Pages, &'static str> =
            Router::new_with_results(routes(), "/a", &user).unwrap();
        assert_eq!(router.push("/settings", &user), Ok(Outcome::Ready));
        user.block_exit = true;
        assert_eq!(router.pop_with("draft", &user), Ok(Outcome::Blocked));
        assert_eq!(router.take_result(), None);
        router.cancel_exit();
        assert!(!router.has_blocked_exit());
        assert_eq!(router.take_result(), None);
        assert_eq!(router.confirm_exit(&user), Ok(Outcome::Unavailable));

        let user = ctx(Session::User);
        let mut router: Router<Ctx, Pages, &'static str> =
            Router::new_with_results(routes(), "/a", &user).unwrap();
        assert_eq!(router.push("/settings", &user), Ok(Outcome::Ready));
        let mut blocked = user;
        blocked.block_exit = true;
        assert_eq!(router.pop_with("draft", &blocked), Ok(Outcome::Blocked));
        assert_eq!(router.take_result(), None);
        assert_eq!(router.confirm_exit(&blocked), Ok(Outcome::Ready));
        assert_eq!(router.location(), Some("/a"));
        assert_eq!(router.take_result(), Some("draft"));
        assert_eq!(router.take_result(), None);
        assert_eq!(router.back(&blocked).unwrap(), Outcome::Ready);
        assert_eq!(router.take_result(), None);

        let mut admin = ctx(Session::Admin);
        let mut router: Router<Ctx, Pages, &'static str> =
            Router::new_with_results(routes(), "/admin", &admin).unwrap();
        assert_eq!(router.push("/admin/users", &admin), Ok(Outcome::Ready));
        admin.session = Session::Loading;
        assert_eq!(router.pop_with("draft", &admin), Ok(Outcome::Pending));
        assert_eq!(router.take_result(), None);
        admin.session = Session::User;
        assert_eq!(router.refresh(&admin).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/admin"));
        assert_eq!(router.take_result(), Some("draft"));

        let mut admin = ctx(Session::Admin);
        let mut router: Router<Ctx, Pages, &'static str> =
            Router::new_with_results(routes(), "/admin", &admin).unwrap();
        assert_eq!(router.push("/admin/users", &admin), Ok(Outcome::Ready));
        admin.session = Session::Guest;
        assert_eq!(router.pop_with("secret", &admin), Ok(Outcome::Ready));
        assert_eq!(router.location(), Some("/login"));
        assert_eq!(router.take_result(), None);

        let allowed = true;
        let mut locked: Router<bool, Pages, &'static str> = Router::new_with_results(
            vec![
                Route::new("/", "home"),
                Route::new("/locked", "locked")
                    .guard(|allowed: &bool, _| {
                        if *allowed {
                            GuardResult::Allow
                        } else {
                            GuardResult::Deny
                        }
                    })
                    .child(Route::new("leaf", "leaf")),
            ],
            "/locked",
            &allowed,
        )
        .unwrap();
        assert_eq!(locked.push("/locked/leaf", &allowed), Ok(Outcome::Ready));
        let denied = false;
        assert_eq!(locked.pop_with("secret", &denied), Ok(Outcome::Denied));
        assert_eq!(locked.location(), Some("/locked/leaf"));
        assert_eq!(locked.take_result(), None);
    }

    #[test]
    fn current_can_exit_checks_guard_state_and_exit_veto() {
        let user = ctx(Session::User);
        let router = Router::new(routes(), "/settings", &user).unwrap();
        assert!(router.current_can_exit(&user));
        let blocked = Ctx {
            session: Session::User,
            block_exit: true,
        };
        assert!(!router.current_can_exit(&blocked));
        let guest = ctx(Session::Guest);
        assert!(router.current_can_exit(&guest));
    }

    #[test]
    fn reset_discards_confirmations_and_undelivered_results() {
        let mut user = ctx(Session::User);
        let mut router = Router::new_with_results(routes(), "/a", &user).unwrap();
        router.push("/settings", &user).unwrap();
        user.block_exit = true;
        assert_eq!(router.pop_with("secret", &user), Ok(Outcome::Blocked));
        router.reset("/", &user).unwrap();
        assert_eq!(router.confirm_exit(&user), Ok(Outcome::Unavailable));
        assert_eq!(router.take_result(), None);
        router.push("/b", &user).unwrap();
        router.pop_with("secret", &user).unwrap();
        router.reset("/", &user).unwrap();
        assert_eq!(router.take_result(), None);
        assert!(!router.can_go_back());
    }

    #[test]
    fn page_identity_tracks_stack_nodes_across_traversal() {
        let user = ctx(Session::User);
        let mut router = Router::new(routes(), "/", &user).unwrap();
        assert_eq!(router.direction(), NavigationDirection::None);
        let root = router.page_id().unwrap();

        let other = Router::new(routes(), "/", &user).unwrap();
        let other_root = other.page_id().unwrap();
        assert_ne!(root, other_root);
        assert_ne!(root.to_string(), other_root.to_string());
        assert!(!root.to_string().contains('/'));

        assert_eq!(router.push("/a", &user).unwrap(), Outcome::Ready);
        let a1 = router.page_id().unwrap();
        assert_ne!(a1, root);
        assert_eq!(router.direction(), NavigationDirection::Forward);

        assert_eq!(router.push("/a", &user).unwrap(), Outcome::Ready);
        let a2 = router.page_id().unwrap();
        assert_ne!(a2, a1);
        assert_eq!(router.direction(), NavigationDirection::Forward);

        assert_eq!(router.pop(&user).unwrap(), Outcome::Ready);
        assert_eq!(router.page_id(), Some(a1));
        assert_eq!(router.direction(), NavigationDirection::Reverse);

        assert_eq!(router.push("/b", &user).unwrap(), Outcome::Ready);
        let b = router.page_id().unwrap();
        assert_ne!(b, a1);
        assert_eq!(router.direction(), NavigationDirection::Forward);

        assert_eq!(router.back(&user).unwrap(), Outcome::Ready);
        assert_eq!(router.page_id(), Some(a1));
        assert_eq!(router.direction(), NavigationDirection::Reverse);
        assert_eq!(router.forward(&user).unwrap(), Outcome::Ready);
        assert_eq!(router.page_id(), Some(b));
        assert_eq!(router.direction(), NavigationDirection::Forward);
        assert_eq!(router.back(&user).unwrap(), Outcome::Ready);
        assert_eq!(router.page_id(), Some(a1));

        assert_eq!(router.replace("/b", &user).unwrap(), Outcome::Ready);
        let replaced = router.page_id().unwrap();
        assert_ne!(replaced, b);
        assert_ne!(replaced, a1);
        assert_eq!(router.direction(), NavigationDirection::Replace);

        assert_eq!(router.go("/a", &user).unwrap(), Outcome::Ready);
        let after_go = router.page_id().unwrap();
        assert_ne!(after_go, replaced);
        assert_eq!(router.direction(), NavigationDirection::Forward);

        assert_eq!(router.reset("/", &user).unwrap(), Outcome::Ready);
        let reset = router.page_id().unwrap();
        assert_ne!(reset, root);
        assert_ne!(reset, after_go);
        assert_eq!(router.direction(), NavigationDirection::None);
        assert!(!router.can_go_back());
        assert!(!router.can_go_forward());
    }

    #[test]
    fn direction_handles_redirects_revocation_and_non_committing_states() {
        let mut user = ctx(Session::User);
        let mut router = Router::new(routes(), "/a", &user).unwrap();
        let initial_a = router.page_id().unwrap();
        assert_eq!(router.direction(), NavigationDirection::None);

        assert_eq!(router.push("/b", &user).unwrap(), Outcome::Ready);
        let b = router.page_id().unwrap();
        assert_eq!(router.direction(), NavigationDirection::Forward);
        assert_eq!(router.refresh(&user).unwrap(), Outcome::Ready);
        assert_eq!(router.page_id(), Some(b));
        assert_eq!(router.direction(), NavigationDirection::Forward);

        assert_eq!(router.push("/admin/users", &user).unwrap(), Outcome::Denied);
        assert_eq!(router.page_id(), Some(b));
        assert_eq!(router.direction(), NavigationDirection::None);

        user.session = Session::Loading;
        assert_eq!(router.push("/settings", &user).unwrap(), Outcome::Pending);
        assert_eq!(router.page_id(), Some(b));
        assert_eq!(router.direction(), NavigationDirection::None);

        let mut admin = ctx(Session::Admin);
        assert_eq!(router.refresh(&admin).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/settings"));
        let settings = router.page_id().unwrap();
        assert_ne!(settings, b);
        assert_eq!(router.direction(), NavigationDirection::Forward);
        assert_eq!(router.refresh(&admin).unwrap(), Outcome::Ready);
        assert_eq!(router.page_id(), Some(settings));
        assert_eq!(router.direction(), NavigationDirection::Forward);

        admin.block_exit = true;
        assert_eq!(router.go("/a", &admin).unwrap(), Outcome::Blocked);
        assert_eq!(router.page_id(), Some(settings));
        assert_eq!(router.direction(), NavigationDirection::None);

        let guest = ctx(Session::Guest);
        let mut redirected = Router::new(routes(), "/a", &guest).unwrap();
        assert_eq!(redirected.direction(), NavigationDirection::None);
        assert_eq!(redirected.go("/settings", &guest).unwrap(), Outcome::Ready);
        assert_eq!(redirected.location(), Some("/login"));
        assert_eq!(redirected.direction(), NavigationDirection::Replace);

        let initial_redirect = Router::new(routes(), "/settings", &guest).unwrap();
        assert_eq!(initial_redirect.location(), Some("/login"));
        assert_eq!(initial_redirect.direction(), NavigationDirection::None);

        let mut revoked = ctx(Session::User);
        let mut protected = Router::new(routes(), "/a", &revoked).unwrap();
        assert_eq!(protected.go("/settings", &revoked).unwrap(), Outcome::Ready);
        assert_eq!(protected.direction(), NavigationDirection::Forward);
        assert_ne!(protected.page_id(), Some(initial_a));
        revoked.session = Session::Guest;
        assert_eq!(protected.refresh(&revoked).unwrap(), Outcome::Ready);
        assert_eq!(protected.location(), Some("/login"));
        assert_eq!(protected.direction(), NavigationDirection::None);

        let mut revoked = ctx(Session::User);
        let mut leaving = Router::new(routes(), "/settings", &revoked).unwrap();
        assert_eq!(leaving.direction(), NavigationDirection::None);
        assert_eq!(
            leaving.push("/settings?tab=2", &revoked).unwrap(),
            Outcome::Ready
        );
        assert_eq!(leaving.direction(), NavigationDirection::Forward);
        revoked.session = Session::Guest;
        assert_eq!(leaving.go("/a", &revoked).unwrap(), Outcome::Ready);
        assert_eq!(leaving.location(), Some("/a"));
        assert_eq!(leaving.direction(), NavigationDirection::None);
    }

    #[test]
    fn initial_pending_resolution_is_not_animated() {
        let mut loading = ctx(Session::Loading);
        let mut router = Router::new(routes(), "/settings", &loading).unwrap();
        assert_eq!(router.page_id(), None);
        assert_eq!(router.direction(), NavigationDirection::None);

        loading.session = Session::User;
        assert_eq!(router.refresh(&loading).unwrap(), Outcome::Ready);
        assert_eq!(router.location(), Some("/settings"));
        assert!(router.page_id().is_some());
        assert_eq!(router.direction(), NavigationDirection::None);
    }
}
