//! Rune rendering adapter for [`Router`].

use rune::{El, col, text};

use crate::{RouteState, Router, Screen};

/// A Rune view function for a page type.
///
/// A page receives the application state and the matched route, so it can read
/// both without navigating or mutating the router. Navigation belongs in event
/// handlers or application polling, followed by [`Router::build`] in the view.
///
/// ```
/// use rune::{El, text};
/// use rune_router::{Page, Route, RouteState, Router};
///
/// struct App {
///     title: String,
/// }
///
/// fn home(app: &App, _: &RouteState) -> El {
///     text(app.title.as_str())
/// }
///
/// fn project(_: &App, route: &RouteState) -> El {
///     text(format!("Project {}", route.param("id").unwrap_or("?")))
/// }
///
/// let app = App { title: "Workspace".into() };
/// let router = Router::new(
///     vec![
///         Route::new("/", home as Page<App>),
///         Route::new("/projects/:id", project as Page<App>),
///     ],
///     "/projects/42",
///     &(),
/// )?;
/// let view = router.build(&app, &());
/// # let _ = view;
/// # Ok::<(), rune_router::RouteError>(())
/// ```
pub type Page<S> = fn(&S, &RouteState) -> El;

impl<G, S, R> Router<G, Page<S>, R> {
    /// Render the current screen with accessible default fallbacks.
    ///
    /// A [`Screen::Page`] invokes its page function with `app` and the matched
    /// route. Missing, denied and pending screens render neutral fallback views
    /// instead, so protected content is never built while access is denied or
    /// still pending. Rendering does not navigate, commit history or clear a
    /// pending action; call the router's navigation methods for that.
    pub fn build(&self, app: &S, ctx: &G) -> El {
        self.build_in(app, ctx, |_, _, child| child)
    }

    /// Wrap an allowed page in shared navigation chrome. The shell receives
    /// the exact match used to build the child, so selection follows history
    /// and redirects. For public pages outside the shell, return `child` as-is.
    /// Pending, forbidden and missing destinations skip the shell entirely.
    pub fn build_in(&self, app: &S, ctx: &G, shell: impl FnOnce(&S, &RouteState, El) -> El) -> El {
        match self.screen(ctx) {
            Screen::Page(page, route) => shell(app, route, page(app, route)),
            Screen::NotFound(route) => not_found_fallback(route),
            Screen::Denied => denied_fallback(),
            Screen::Pending => pending_fallback(),
        }
    }

    /// Render the current screen with custom denied, pending and not-found views.
    ///
    /// `denied` and `pending` build the fallback element for those screens.
    /// `not_found` receives the state of the unmatched location, including its
    /// full [`RouteState::location`], for example to show what was requested.
    ///
    /// ```
    /// use rune::{El, text};
    /// use rune_router::{Page, Route, RouteState, Router};
    ///
    /// fn page(_: &(), _: &RouteState) -> El {
    ///     text("page")
    /// }
    ///
    /// let router = Router::new(vec![Route::new("/", page as Page<()>)], "/", &())?;
    /// let view = router.build_with(
    ///     &(),
    ///     &(),
    ///     || text("Sign in to continue"),
    ///     || text("Checking your session"),
    ///     |route| text(format!("Nothing at {}", route.location())),
    /// );
    /// # let _ = view;
    /// # Ok::<(), rune_router::RouteError>(())
    /// ```
    pub fn build_with(
        &self,
        app: &S,
        ctx: &G,
        denied: impl FnOnce() -> El,
        pending: impl FnOnce() -> El,
        not_found: impl FnOnce(&RouteState) -> El,
    ) -> El {
        match self.screen(ctx) {
            Screen::Page(page, route) => page(app, route),
            Screen::NotFound(route) => not_found(route),
            Screen::Denied => denied(),
            Screen::Pending => pending(),
        }
    }
}

fn denied_fallback() -> El {
    fallback(
        "rune-router-denied",
        "alert",
        "Access denied",
        "You do not have permission to view this page.",
    )
}

fn pending_fallback() -> El {
    fallback(
        "rune-router-pending",
        "status",
        "Checking access",
        "Waiting for permission to view this page.",
    )
}

fn not_found_fallback(route: &RouteState) -> El {
    fallback(
        "rune-router-not-found",
        "alert",
        "Page not found",
        format!("No page matches {}.", route.location()),
    )
}

fn fallback(
    key: &'static str,
    role: &'static str,
    title: &'static str,
    body: impl Into<String>,
) -> El {
    col()
        .key(key)
        .w_full()
        .h_full()
        .center()
        .padding(24.0)
        .gap(8.0)
        .role(role)
        .child(text(title).role("heading"))
        .child(text(body.into()))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use rune::{El, text};

    use crate::{GuardResult, Outcome, Page, Route, RouteState, Router};

    fn page(_: &(), _: &RouteState) -> El {
        text("page")
    }

    fn deny(_: &(), _: &RouteState) -> GuardResult {
        GuardResult::Deny
    }

    fn pending(_: &(), _: &RouteState) -> GuardResult {
        GuardResult::Pending
    }

    fn base_router(extra: Vec<Route<(), Page<()>>>) -> Router<(), Page<()>> {
        let mut routes = vec![Route::new("/", page as Page<()>)];
        routes.extend(extra);
        Router::new(routes, "/", &()).expect("valid routes and initial location")
    }

    #[test]
    fn not_found_fallback_receives_location() {
        let router = Router::new(
            vec![Route::new("/", page as Page<()>)],
            "/missing?tab=members",
            &(),
        )
        .expect("valid routes and initial location");
        let denied = Cell::new(0);
        let pending = Cell::new(0);
        let missing = Cell::new(0);
        let location = RefCell::new(None::<String>);

        let _view = router.build_with(
            &(),
            &(),
            || {
                denied.set(denied.get() + 1);
                text("custom denied")
            },
            || {
                pending.set(pending.get() + 1);
                text("custom pending")
            },
            |route| {
                missing.set(missing.get() + 1);
                location.replace(Some(route.location().to_owned()));
                text("custom missing")
            },
        );

        assert_eq!((denied.get(), pending.get(), missing.get()), (0, 0, 1));
        assert_eq!(location.borrow().as_deref(), Some("/missing?tab=members"));
    }

    #[test]
    fn denied_fallback_dispatches_without_rendering_page() {
        let mut router = base_router(vec![Route::new("/secret", page as Page<()>).guard(deny)]);
        assert_eq!(
            router.go("/secret", &()).expect("guarded navigation"),
            Outcome::Denied
        );

        let denied = Cell::new(0);
        let pending = Cell::new(0);
        let missing = Cell::new(0);
        let _view = router.build_with(
            &(),
            &(),
            || {
                denied.set(denied.get() + 1);
                text("custom denied")
            },
            || {
                pending.set(pending.get() + 1);
                text("custom pending")
            },
            |_| {
                missing.set(missing.get() + 1);
                text("custom missing")
            },
        );

        assert_eq!((denied.get(), pending.get(), missing.get()), (1, 0, 0));
    }

    #[test]
    fn pending_fallback_dispatches() {
        let mut router = base_router(vec![
            Route::new("/waiting", page as Page<()>).guard(pending),
        ]);
        assert_eq!(
            router.go("/waiting", &()).expect("guarded navigation"),
            Outcome::Pending
        );

        let denied = Cell::new(0);
        let pending = Cell::new(0);
        let missing = Cell::new(0);
        let _view = router.build_with(
            &(),
            &(),
            || {
                denied.set(denied.get() + 1);
                text("custom denied")
            },
            || {
                pending.set(pending.get() + 1);
                text("custom pending")
            },
            |_| {
                missing.set(missing.get() + 1);
                text("custom missing")
            },
        );

        assert_eq!((denied.get(), pending.get(), missing.get()), (0, 1, 0));
    }

    #[test]
    fn page_screen_does_not_invoke_fallbacks() {
        let router = base_router(Vec::new());
        let calls = Cell::new(0);
        let _view = router.build_with(
            &(),
            &(),
            || {
                calls.set(calls.get() + 1);
                text("custom denied")
            },
            || {
                calls.set(calls.get() + 1);
                text("custom pending")
            },
            |_| {
                calls.set(calls.get() + 1);
                text("custom missing")
            },
        );
        assert_eq!(calls.get(), 0);
    }
}
