//! Simulated authentication and role-based routing with rune-material.
//!
//! No credentials or network are used: the app owns a fake session, simulates
//! restoration, and clears private data on expiry and sign-out.

use rune::{AppSpec, Cx, El, ScrollSpec, TextEdit, col, el, row, text};
use rune_material::{
    Button, ButtonVariant, CHECK, Card, CardVariant, DESCRIPTION, Divider, FontScale, Ink, LOCK,
    ListItem, Progress, Radio, TextField, Theme, TopAppBar,
};
use rune_router::{GuardResult, Outcome, Page, Route, RouteState, Router, Screen};

#[cfg(test)]
mod tests;

const LOGIN: &str = "/login";
const DASHBOARD: &str = "/dashboard?filter=recent";
const ADMIN: &str = "/dashboard/admin?section=roles";
const FALLBACK: &str = "/dashboard";
const RESTORE_SECONDS: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Member,
    Admin,
}

impl Role {
    fn label(self) -> &'static str {
        match self {
            Self::Member => "Member",
            Self::Admin => "Administrator",
        }
    }

    fn session(self) -> Session {
        match self {
            Self::Member => Session::Member,
            Self::Admin => Session::Admin,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Session {
    Loading,
    Guest,
    Member,
    Admin,
}

impl Session {
    fn label(self) -> &'static str {
        match self {
            Self::Loading => "Restoring",
            Self::Guest => "Guest",
            Self::Member => "Member",
            Self::Admin => "Administrator",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Policy {
    session: Session,
}

struct State {
    theme: Theme,
    fonts: FontScale,
    ink: Ink,
    policy: Policy,
    router: Router<Policy, Page<State>>,
    saved_role: Option<Role>,
    clock: f64,
    restore_at: Option<f64>,
    login_role: Role,
    notice: Option<String>,
    intended: Option<String>,
    private_draft: TextEdit,
    private_cache: u32,
}

fn protected_guard(policy: &Policy, _: &RouteState) -> GuardResult {
    match policy.session {
        Session::Loading => GuardResult::Pending,
        Session::Guest => GuardResult::Login(LOGIN.into()),
        Session::Member | Session::Admin => GuardResult::Allow,
    }
}

fn admin_guard(policy: &Policy, _: &RouteState) -> GuardResult {
    match policy.session {
        Session::Loading => GuardResult::Pending,
        Session::Guest => GuardResult::Login(LOGIN.into()),
        Session::Member => GuardResult::Deny,
        Session::Admin => GuardResult::Allow,
    }
}

fn login_guard(policy: &Policy, _: &RouteState) -> GuardResult {
    match policy.session {
        Session::Loading => GuardResult::Pending,
        Session::Guest => GuardResult::Allow,
        Session::Member | Session::Admin => GuardResult::Redirect(FALLBACK.into()),
    }
}

fn routes() -> Vec<Route<Policy, Page<State>>> {
    vec![
        Route::new(LOGIN, page_login as Page<State>).guard(login_guard),
        Route::<Policy, Page<State>>::new("/dashboard", page_dashboard)
            .guard(protected_guard)
            .child(Route::<Policy, Page<State>>::new("admin", page_admin).guard(admin_guard)),
    ]
}

fn router_for(session: Session, initial: &str) -> Router<Policy, Page<State>> {
    let policy = Policy { session };
    Router::new(routes(), initial, &policy).expect("static routes and initial location are valid")
}

fn init() -> State {
    let fonts = FontScale::from_desktop();
    let mut theme = Theme::light();
    fonts.apply(&mut theme);
    State {
        theme,
        fonts,
        ink: Ink::new(),
        policy: Policy {
            session: Session::Loading,
        },
        router: router_for(Session::Loading, ADMIN),
        saved_role: None,
        clock: 0.0,
        restore_at: Some(RESTORE_SECONDS),
        login_role: Role::Member,
        notice: None,
        intended: Some(ADMIN.to_owned()),
        private_draft: TextEdit::new(""),
        private_cache: 0,
    }
}

impl State {
    fn clear_private(&mut self) {
        self.private_draft = TextEdit::new("");
        self.private_cache = 0;
    }

    fn go_dashboard(&mut self) {
        self.router
            .go(DASHBOARD, &self.policy)
            .expect("dashboard route is valid");
    }

    fn go_home(&mut self) {
        let target = if self.policy.session == Session::Guest {
            LOGIN
        } else {
            DASHBOARD
        };
        self.router
            .go(target, &self.policy)
            .expect("home route is valid");
    }

    fn open_admin(&mut self) {
        self.router
            .go(ADMIN, &self.policy)
            .expect("admin route is valid");
    }

    fn back(&mut self) {
        let outcome = self
            .router
            .back(&self.policy)
            .expect("history traversal resolves");
        self.after_history(outcome);
    }

    fn forward(&mut self) {
        let outcome = self
            .router
            .forward(&self.policy)
            .expect("history traversal resolves");
        self.after_history(outcome);
    }

    fn after_history(&mut self, outcome: Outcome) {
        if outcome != Outcome::Unavailable && self.policy.session == Session::Guest {
            self.intended = None;
            self.notice = Some("Guards rechecked while signed out. Sign in to continue.".into());
        }
    }

    fn sign_in(&mut self) {
        let role = self.login_role;
        self.policy.session = role.session();
        self.saved_role = Some(role);
        self.notice = None;
        self.intended = None;
        self.router
            .resume_or(FALLBACK, &self.policy)
            .expect("sign-in destination is valid");
    }

    fn expire(&mut self) {
        let intended = self.router.location().unwrap_or(FALLBACK).to_owned();
        self.policy.session = Session::Guest;
        self.saved_role = None;
        self.login_role = Role::Member;
        self.clear_private();
        self.intended = Some(intended);
        self.notice =
            Some("Session expired. Sign in again to resume your requested destination.".into());
        self.router
            .refresh(&self.policy)
            .expect("expiry redirect resolves");
    }

    fn sign_out(&mut self) {
        self.policy.session = Session::Guest;
        self.saved_role = None;
        self.login_role = Role::Member;
        self.clear_private();
        self.intended = None;
        self.notice =
            Some("Signed out. Private workspace data and navigation history were cleared.".into());
        self.router
            .reset(LOGIN, &self.policy)
            .expect("login route is valid");
    }

    fn simulate_reload(&mut self) {
        let target = self.router.location().unwrap_or(LOGIN).to_owned();
        self.policy.session = Session::Loading;
        self.restore_at = Some(self.clock + RESTORE_SECONDS);
        self.intended = if target.starts_with("/dashboard") {
            Some(target.clone())
        } else {
            None
        };
        self.notice = None;
        self.router
            .reset(&target, &self.policy)
            .expect("reload location is valid");
    }

    fn complete_restore(&mut self) {
        self.restore_at = None;
        self.policy.session = match self.saved_role {
            Some(role) => role.session(),
            None => Session::Guest,
        };
        self.router
            .refresh(&self.policy)
            .expect("restored destination resolves");
    }
}

fn caption(t: &Theme, content: impl rune::IntoTextStr) -> El {
    text(content)
        .font(t.type_scale.body_medium)
        .color(t.color.on_surface_variant)
        .wrap()
}

fn heading(t: &Theme, content: impl rune::IntoTextStr) -> El {
    text(content)
        .font(t.type_scale.headline_small)
        .color(t.color.on_surface)
        .role("heading")
}

fn title(t: &Theme, content: impl rune::IntoTextStr) -> El {
    text(content)
        .font(t.type_scale.title_medium)
        .color(t.color.on_surface)
}

fn pill(t: &Theme, label: &str) -> El {
    el().px(12.0)
        .py(4.0)
        .radius(t.shape.corner_full)
        .fill(t.color.secondary_container)
        .child(
            text(label)
                .font(t.type_scale.label_medium)
                .color(t.color.on_secondary_container),
        )
}

fn history_controls(s: &State, t: &Theme) -> El {
    row()
        .gap(4.0)
        .center_y()
        .child(
            Button::new("Back")
                .variant(ButtonVariant::Text)
                .key("history-back")
                .disabled(!s.router.can_go_back())
                .ink(&s.ink)
                .build(t)
                .on_press(|s: &mut State| s.back()),
        )
        .child(
            Button::new("Forward")
                .variant(ButtonVariant::Text)
                .key("history-forward")
                .disabled(!s.router.can_go_forward())
                .ink(&s.ink)
                .build(t)
                .on_press(|s: &mut State| s.forward()),
        )
}

fn page_login(s: &State, _: &RouteState) -> El {
    let t = &s.theme;
    let c = &t.color;

    let mut body = col()
        .w_full()
        .gap(16.0)
        .child(title(t, "Choose a simulated role"))
        .child(caption(
            t,
            "This demo keeps a fake session in app memory. No credentials are sent, checked or stored, and no network is used.",
        ));

    if let Some(notice) = &s.notice {
        body = body.child(
            el().w_full()
                .padding(12.0)
                .radius(t.shape.corner_medium)
                .fill(c.secondary_container)
                .child(
                    text(notice.clone())
                        .key("login-notice")
                        .font(t.type_scale.body_medium)
                        .color(c.on_secondary_container)
                        .wrap(),
                ),
        );
    }

    if let Some(path) = &s.intended {
        body = body.child(
            col().w_full()
                .gap(4.0)
                .padding(12.0)
                .radius(t.shape.corner_medium)
                .fill(c.surface_container_high)
                .child(
                    text("Requested destination (path and query)")
                        .font(t.type_scale.label_medium)
                        .color(c.on_surface_variant),
                )
                .child(
                    text(path.clone())
                        .key("intended-destination")
                        .font(t.type_scale.body_medium)
                        .color(c.on_surface)
                        .wrap(),
                )
                .child(
                    text("Restored after sign-in when your role allows it; otherwise the router falls back to the dashboard.")
                        .font(t.type_scale.body_small)
                        .color(c.on_surface_variant)
                        .wrap(),
                ),
        );
    }

    let role_row = |role: Role, key: &'static str, detail: &str| {
        let selected = s.login_role == role;
        row()
            .grow(1.0)
            .min_w(240.0)
            .gap(12.0)
            .center_y()
            .child(
                Radio::new(selected, role.label())
                    .key(key)
                    .build(t)
                    .on_press(move |s: &mut State| s.login_role = role),
            )
            .child(
                col()
                    .gap(2.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .child(
                        text(role.label())
                            .font(t.type_scale.body_large)
                            .color(c.on_surface),
                    )
                    .child(
                        text(detail.to_owned())
                            .font(t.type_scale.body_small)
                            .color(c.on_surface_variant)
                            .wrap(),
                    ),
            )
    };

    body = body
        .child(
            text("Role")
                .font(t.type_scale.label_large)
                .color(c.on_surface_variant),
        )
        .child(
            row()
                .w_full()
                .gap(24.0)
                .flex_wrap()
                .items_start()
                .child(role_row(
                    Role::Member,
                    "role-member",
                    "Dashboard and private notes",
                ))
                .child(role_row(
                    Role::Admin,
                    "role-admin",
                    "Also unlocks the admin console",
                )),
        )
        .child(
            row()
                .gap(12.0)
                .center_y()
                .child(
                    Button::new(format!("Sign in as {}", s.login_role.label()))
                        .key("sign-in")
                        .ink(&s.ink)
                        .build(t)
                        .on_press(|s: &mut State| s.sign_in()),
                )
                .child(caption(t, "Guest-only route")),
        );

    let card = Card::new()
        .variant(CardVariant::Elevated)
        .key("login-card")
        .width(620.0)
        .padding(24.0)
        .child(body)
        .build(t);

    let history_available = s.router.can_go_back() || s.router.can_go_forward();
    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            Button::new("Reload demo")
                .variant(ButtonVariant::Text)
                .key("reload-demo")
                .ink(&s.ink)
                .build(t)
                .on_press(|s: &mut State| s.simulate_reload()),
        )
        .child(history_controls(s, t))
        .child(
            text(if history_available {
                "History available"
            } else {
                "No history"
            })
            .font(t.type_scale.label_small)
            .color(c.on_surface_variant),
        );

    col()
        .w_full()
        .h_full()
        .fill(c.surface)
        .padding(24.0)
        .center()
        .child(
            col()
                .w(620.0)
                .gap(16.0)
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("Sign in to Workspace")
                                .font(t.type_scale.headline_medium)
                                .color(c.on_surface)
                                .role("heading"),
                        )
                        .child(caption(
                            t,
                            "Protected routing with an app-owned simulated session.",
                        )),
                )
                .child(card)
                .child(footer),
        )
}

fn page_dashboard(s: &State, route: &RouteState) -> El {
    let t = &s.theme;
    let c = &t.color;

    col().w_full()
        .key("dashboard")
        .gap(24.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(heading(t, "Dashboard"))
                        .child(caption(
                            t,
                            "Protected parent route inside the shared shell.",
                        )),
                )
                .child(pill(t, s.policy.session.label())),
        )
        .child(
            Card::new()
                .variant(CardVariant::Filled)
                .key("private-card")
                .padding(20.0)
                .child(
                    col().w_full()
                        .gap(16.0)
                        .child(title(t, "Private workspace"))
                        .child(caption(
                            t,
                            format!(
                                "Signed in as {}. App-owned data is cleared when the session expires or you sign out.",
                                s.policy.session.label()
                            ),
                        ))
                        .child(
                            TextField::new(&s.private_draft, "Private workspace note")
                                .key("private-draft")
                                .build(t)
                                .on_edit(|s: &mut State| &mut s.private_draft),
                        )
                        .child(
                            row()
                                .gap(12.0)
                                .center_y()
                                .child(
                                    Button::new("Open admin console")
                                        .key("open-admin")
                                        .ink(&s.ink)
                                        .build(t)
                                        .on_press(|s: &mut State| s.open_admin()),
                                )
                                .child(caption(
                                    t,
                                    format!("{} private drafts cached", s.private_cache),
                                )),
                        ),
                )
                .build(t)
                .w_full(),
        )
        .child(
            Card::new()
                .variant(CardVariant::Outlined)
                .key("route-card")
                .padding(20.0)
                .child(
                    col().w_full()
                        .gap(8.0)
                        .child(title(t, "Routing state"))
                        .child(
                            text(format!("Location: {}", route.location()))
                                .key("dashboard-location")
                                .font(t.type_scale.body_small)
                                .color(c.on_surface_variant)
                                .wrap(),
                        )
                        .child(caption(
                            t,
                            "The parent route requires a valid session. The admin child additionally requires the Administrator role and is denied for Members.",
                        )),
                )
                .build(t)
                .w_full(),
        )
}

fn page_admin(s: &State, route: &RouteState) -> El {
    let t = &s.theme;
    let c = &t.color;
    let section = route.query("section").unwrap_or("overview");

    col().w_full()
        .key("admin-panel")
        .gap(24.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(heading(t, "Admin console"))
                        .child(caption(
                            t,
                            "Administrator-only child route under the protected parent.",
                        )),
                )
                .child(pill(t, "Administrator")),
        )
        .child(
            Card::new()
                .variant(CardVariant::Filled)
                .key("admin-query-card")
                .padding(20.0)
                .child(
                    col().w_full()
                        .gap(12.0)
                        .child(
                            text(format!("Section: {section}"))
                                .key("admin-section")
                                .font(t.type_scale.title_medium)
                                .color(c.on_surface),
                        )
                        .child(caption(
                            t,
                            "The router preserved this child location and its query across sign-in and expiry redirects.",
                        ))
                        .child(
                            text(format!("Location: {}", route.location()))
                                .key("admin-location")
                                .font(t.type_scale.body_small)
                                .color(c.on_surface_variant)
                                .wrap(),
                        ),
                )
                .build(t)
                .w_full(),
        )
        .child(
            Card::new()
                .variant(CardVariant::Outlined)
                .key("admin-tools-card")
                .padding(20.0)
                .child(
                    col().w_full()
                        .gap(12.0)
                        .child(title(t, "Administrator tools"))
                        .child(caption(
                            t,
                            "Route guards only control which UI is built. In a real app the server still authorizes every protected operation.",
                        ))
                        .child(
                            row()
                                .gap(12.0)
                                .center_y()
                                .child(
                                    Button::new("Back to dashboard")
                                        .variant(ButtonVariant::Outlined)
                                        .key("admin-dashboard")
                                        .ink(&s.ink)
                                        .build(t)
                                        .on_press(|s: &mut State| s.go_dashboard()),
                                )
                                .child(caption(
                                    t,
                                    format!("Signed in with the {} role.", s.policy.session.label()),
                                )),
                        ),
                )
                .build(t)
                .w_full(),
        )
}

fn sidebar(s: &State, route: &RouteState) -> El {
    let t = &s.theme;
    let c = &t.color;
    let dashboard_selected = route.path() == "/dashboard";
    let admin_selected = route.path() == "/dashboard/admin";

    let dashboard_item = ListItem::new("Dashboard")
        .supporting("Protected parent")
        .leading_icon(&DESCRIPTION)
        .selected(dashboard_selected)
        .key("nav-dashboard")
        .ink(&s.ink)
        .build(t)
        .role("button")
        .label("Dashboard")
        .focusable(true)
        .on_press(|s: &mut State| s.go_dashboard());
    let dashboard_item = if dashboard_selected {
        dashboard_item
            .fill(c.secondary_container)
            .radius(t.shape.corner_full)
    } else {
        dashboard_item
    };

    let admin_item = ListItem::new("Admin console")
        .supporting("Administrator only")
        .leading_icon(&LOCK)
        .selected(admin_selected)
        .key("nav-admin")
        .ink(&s.ink)
        .build(t)
        .role("button")
        .label("Admin console")
        .focusable(true)
        .on_press(|s: &mut State| s.open_admin());
    let admin_item = if admin_selected {
        admin_item
            .fill(c.secondary_container)
            .radius(t.shape.corner_full)
    } else {
        admin_item
    };

    let nav = Card::new()
        .variant(CardVariant::Outlined)
        .key("nav-card")
        .width(260.0)
        .padding(12.0)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    text("Navigate")
                        .font(t.type_scale.label_large)
                        .color(c.on_surface_variant),
                )
                .child(dashboard_item)
                .child(admin_item),
        )
        .build(t);

    let session = Card::new()
        .variant(CardVariant::Outlined)
        .key("session-card")
        .width(260.0)
        .padding(16.0)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(rune::icon(&CHECK, 18.0).color(c.primary))
                        .child(title(t, "Active session")),
                )
                .child(
                    text(format!("Role: {}", s.policy.session.label()))
                        .key("session-role")
                        .font(t.type_scale.body_medium)
                        .color(c.on_surface),
                )
                .child(caption(
                    t,
                    "Simulated session: app-owned memory only; no credentials or network.",
                ))
                .child(
                    text(format!("Private cache: {} drafts", s.private_cache))
                        .key("private-cache")
                        .font(t.type_scale.body_small)
                        .color(c.on_surface_variant),
                ),
        )
        .build(t);

    let history_available = s.router.can_go_back() || s.router.can_go_forward();
    let history = Card::new()
        .variant(CardVariant::Outlined)
        .key("history-card")
        .width(260.0)
        .padding(16.0)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(title(t, "History"))
                .child(
                    text(format!("Location: {}", route.location()))
                        .key("current-location")
                        .font(t.type_scale.body_small)
                        .color(c.on_surface_variant)
                        .wrap(),
                )
                .child(history_controls(s, t))
                .child(caption(
                    t,
                    if history_available {
                        "History available · every traversal rechecks guards."
                    } else {
                        "No history · sign-out clears stacks and history."
                    },
                )),
        )
        .build(t);

    col()
        .w(260.0)
        .min_w(260.0)
        .gap(16.0)
        .child(nav)
        .child(session)
        .child(history)
}

fn shell(s: &State, route: &RouteState, child: El) -> El {
    let t = &s.theme;
    let c = &t.color;
    let bar = TopAppBar::new("Workspace")
        .action(
            Button::new("Reload demo")
                .variant(ButtonVariant::Text)
                .key("reload-demo")
                .ink(&s.ink)
                .build(t)
                .on_press(|s: &mut State| s.simulate_reload()),
        )
        .action(
            Button::new("Expire session")
                .variant(ButtonVariant::Text)
                .key("expire-session")
                .ink(&s.ink)
                .build(t)
                .on_press(|s: &mut State| s.expire()),
        )
        .action(
            Button::new("Sign out")
                .variant(ButtonVariant::Text)
                .key("logout")
                .ink(&s.ink)
                .build(t)
                .on_press(|s: &mut State| s.sign_out()),
        )
        .build(t);

    col()
        .w_full()
        .h_full()
        .fill(c.surface)
        .child(bar)
        .child(Divider::new().build(t))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(24.0)
                .padding(24.0)
                .child(sidebar(s, route))
                .child(
                    col()
                        .key("page-scroll")
                        .grow(1.0)
                        .min_w(0.0)
                        .min_h(0.0)
                        .gap(24.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(child),
                ),
        )
}

fn pending(s: &State) -> El {
    let t = &s.theme;
    let c = &t.color;

    col().w_full()
        .h_full()
        .fill(c.surface)
        .padding(24.0)
        .center()
        .child(
            Card::new()
                .variant(CardVariant::Elevated)
                .key("pending-screen")
                .width(520.0)
                .padding(28.0)
                .child(
                    col().w_full()
                        .gap(16.0)
                        .child(rune::icon(&LOCK, 28.0).color(c.primary))
                        .child(
                            text("Restoring your session")
                                .font(t.type_scale.headline_small)
                                .color(c.on_surface)
                                .role("heading"),
                        )
                        .child(caption(
                            t,
                            "The app is checking its simulated, app-owned session. No network request is made.",
                        ))
                        .child(
                            Progress::new(0.45)
                                .key("restore-progress")
                                .label("Restoring session")
                                .build(t),
                        )
                        .child(
                            Button::new("Complete restoration")
                                .key("restore-now")
                                .ink(&s.ink)
                                .build(t)
                                .on_press(|s: &mut State| s.complete_restore()),
                        )
                        .child(caption(
                            t,
                            "Restoration finishes automatically after a short simulated delay, restoring the saved role or returning to guest sign-in.",
                        )),
                )
                .build(t)
                .role("status"),
        )
}

fn denied(s: &State) -> El {
    let t = &s.theme;
    let c = &t.color;

    col().w_full()
        .h_full()
        .fill(c.surface)
        .padding(24.0)
        .center()
        .child(
            Card::new()
                .variant(CardVariant::Elevated)
                .key("denied-screen")
                .width(540.0)
                .padding(28.0)
                .child(
                    col().w_full()
                        .gap(16.0)
                        .child(rune::icon(&LOCK, 28.0).color(c.error))
                        .child(
                            text("Administrator access required")
                                .font(t.type_scale.headline_small)
                                .color(c.on_surface)
                                .role("heading"),
                        )
                        .child(caption(
                            t,
                            format!(
                                "You are signed in as {}. The admin console is an administrator-only child route, so the router denied the destination without adding it to history.",
                                s.policy.session.label()
                            ),
                        ))
                        .child(caption(
                            t,
                            "No private page content is kept on screen while access is denied.",
                        ))
                        .child(
                            row()
                                .gap(8.0)
                                .center_y()
                                .child(
                                    Button::new("Return to dashboard")
                                        .key("denied-back")
                                        .ink(&s.ink)
                                        .build(t)
                                        .on_press(|s: &mut State| s.go_dashboard()),
                                )
                                .child(
                                    Button::new("Sign out")
                                        .variant(ButtonVariant::Outlined)
                                        .key("denied-logout")
                                        .ink(&s.ink)
                                        .build(t)
                                        .on_press(|s: &mut State| s.sign_out()),
                                ),
                        ),
                )
                .build(t)
                .role("alert"),
        )
}

fn not_found(s: &State, route: &RouteState) -> El {
    let t = &s.theme;
    let c = &t.color;
    let label = if s.policy.session == Session::Guest {
        "Go to sign in"
    } else {
        "Go to dashboard"
    };

    col()
        .w_full()
        .h_full()
        .fill(c.surface)
        .padding(24.0)
        .center()
        .child(
            Card::new()
                .variant(CardVariant::Elevated)
                .key("not-found-screen")
                .width(520.0)
                .padding(28.0)
                .child(
                    col()
                        .w_full()
                        .gap(16.0)
                        .child(heading(t, "Page not found"))
                        .child(caption(
                            t,
                            format!("No route matches {}.", route.location()),
                        ))
                        .child(
                            Button::new(label)
                                .key("not-found-home")
                                .ink(&s.ink)
                                .build(t)
                                .on_press(|s: &mut State| s.go_home()),
                        ),
                )
                .build(t)
                .role("alert"),
        )
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    match s.router.screen(&s.policy) {
        Screen::Page(page, route) if route.path() == LOGIN => page(s, route),
        Screen::Page(page, route) => {
            let child = page(s, route);
            shell(s, route, child)
        }
        Screen::Denied => denied(s),
        Screen::Pending => pending(s),
        Screen::NotFound(route) => not_found(s, route),
    }
}

fn reset(s: &mut State, session: Session, saved: Option<Role>, login_role: Role, initial: &str) {
    s.fonts = Default::default();
    s.theme = Theme::light();
    s.ink = Ink::new();
    s.policy = Policy { session };
    s.saved_role = saved;
    s.clock = 0.0;
    s.restore_at = None;
    s.login_role = login_role;
    s.notice = None;
    s.intended = None;
    s.private_draft = TextEdit::new("");
    s.private_cache = 0;
    s.router = router_for(session, initial);
}

fn scene_login(s: &mut State) {
    reset(s, Session::Guest, None, Role::Member, ADMIN);
    s.intended = Some(ADMIN.to_owned());
}

fn scene_dashboard(s: &mut State) {
    reset(
        s,
        Session::Member,
        Some(Role::Member),
        Role::Member,
        DASHBOARD,
    );
    s.private_draft = TextEdit::new("Quarterly planning notes");
    s.private_cache = 2;
}

fn scene_admin(s: &mut State) {
    reset(s, Session::Admin, Some(Role::Admin), Role::Admin, ADMIN);
    s.private_draft = TextEdit::new("Admin runbook notes");
    s.private_cache = 2;
}

fn scene_pending(s: &mut State) {
    reset(s, Session::Loading, Some(Role::Admin), Role::Admin, ADMIN);
    s.restore_at = Some(RESTORE_SECONDS);
    s.intended = Some(ADMIN.to_owned());
    s.private_draft = TextEdit::new("Restored private note");
    s.private_cache = 1;
}

fn scene_denied(s: &mut State) {
    reset(
        s,
        Session::Member,
        Some(Role::Member),
        Role::Member,
        DASHBOARD,
    );
    s.private_draft = TextEdit::new("Quarterly planning notes");
    s.private_cache = 2;
    let outcome = s
        .router
        .push(ADMIN, &s.policy)
        .expect("admin route is valid");
    assert_eq!(outcome, Outcome::Denied);
}

type Scene = (&'static str, fn(&mut State));
const SCENES: &[Scene] = &[
    ("login", scene_login),
    ("dashboard", scene_dashboard),
    ("admin", scene_admin),
    ("pending", scene_pending),
    ("denied", scene_denied),
];

fn main() {
    rune::run(AppSpec::<State> {
        scenes: SCENES,
        setup: Some(|s, waker| s.fonts.watch(waker)),
        on_key: Some(|s, event, tx| s.fonts.on_key(event, &mut s.theme, tx)),
        poll: Some(poll),
        ..AppSpec::new("rune-material authentication", (1040.0, 760.0), init, view)
    });
}

fn poll(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    s.clock = now;
    let mut changed = s.ink.poll(now);
    if s.policy.session == Session::Loading && s.restore_at.is_some_and(|at| now >= at) {
        s.complete_restore();
        changed = true;
    }
    s.fonts.poll(&mut s.theme, tx) || changed
}
