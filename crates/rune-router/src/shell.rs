//! Stateful navigation shells with independent named branch routers.
//!
//! A shell owns one [`Router`] per branch and keeps each branch's history and
//! pending navigation separate. Switching branches rechecks the destination
//! branch's guards. Form data and other page state stay application-owned.
//! Explicit logout should replace the whole shell with a fresh instance so
//! inactive branch histories and pending confirmations are discarded too.

use serde_json::{Value, json};

use crate::router::{Outcome, RouteError, Router, Screen};

const SNAPSHOT_VERSION: u64 = 1;
/// Keeps hostile shell input bounded before JSON parsing.
const MAX_SNAPSHOT_BYTES: usize = 8 * 1024 * 1024;

struct Branch<G, P, R> {
    name: String,
    router: Router<G, P, R>,
}

/// Owns independent named branch routers and the active branch selection.
///
/// The default result type `R = ()` matches [`Router`]. Page and form state is
/// never stored here; only routers, branch names and a pending switch survive.
///
/// ```
/// use rune_router::{Route, Router, StatefulShell};
///
/// let files = Router::new(vec![
///     Route::new("/files", "List").child(Route::new(":id", "Editor")),
/// ], "/files", &())?;
/// let settings = Router::new(vec![Route::new("/settings", "Settings")], "/settings", &())?;
/// let mut tabs = StatefulShell::new(vec![("files", files), ("settings", settings)], "files", &())?;
/// tabs.router_mut().push("/files/42", &())?;
/// tabs.switch("settings", &())?;
/// assert!(!tabs.router().can_pop());
/// tabs.switch("files", &())?;
/// assert_eq!(tabs.router().location(), Some("/files/42"));
/// assert!(tabs.router().can_pop());
/// # Ok::<(), rune_router::RouteError>(())
/// ```
pub struct StatefulShell<G, P, R = ()> {
    branches: Vec<Branch<G, P, R>>,
    active: usize,
    pending_switch: Option<usize>,
}

impl<G, P, R> StatefulShell<G, P, R> {
    /// Creates a shell from unique branch names and their routers.
    ///
    /// The active branch must exist and is rechecked against `ctx` once so its
    /// guard state reflects the context the shell was created with. Logout
    /// code should replace the shell through this constructor to drop every
    /// inactive branch history and any pending confirmation.
    pub fn new(
        branches: Vec<(&str, Router<G, P, R>)>,
        active: &str,
        ctx: &G,
    ) -> Result<Self, RouteError> {
        if branches.is_empty() {
            return Err(RouteError::InvalidState);
        }
        let mut named = Vec::with_capacity(branches.len());
        for (name, router) in branches {
            if name.is_empty()
                || named
                    .iter()
                    .any(|branch: &Branch<G, P, R>| branch.name.as_str() == name)
            {
                return Err(RouteError::InvalidState);
            }
            named.push(Branch {
                name: name.to_owned(),
                router,
            });
        }
        let active = named
            .iter()
            .position(|branch| branch.name.as_str() == active)
            .ok_or(RouteError::InvalidState)?;
        let mut shell = Self {
            branches: named,
            active,
            pending_switch: None,
        };
        shell.branches[active].router.activate(ctx)?;
        Ok(shell)
    }

    /// Returns the name of the active branch.
    pub fn active(&self) -> &str {
        &self.branches[self.active].name
    }

    /// Returns the active branch router.
    pub fn router(&self) -> &Router<G, P, R> {
        &self.branches[self.active].router
    }

    /// Returns the active branch router for navigation.
    pub fn router_mut(&mut self) -> &mut Router<G, P, R> {
        // A subsequent navigation must not leave an old confirmation able
        // to switch away from a different page.
        self.pending_switch = None;
        &mut self.branches[self.active].router
    }

    /// Activates `name`, rechecking its guards with [`Router::refresh`].
    ///
    /// Leaving the active branch runs its current exit check first. When that
    /// check vetoes the departure, the switch is remembered for
    /// [`StatefulShell::confirm_switch`] or [`StatefulShell::cancel_switch`] and
    /// [`Outcome::Blocked`] is returned without activating the target branch.
    /// A target branch with no committed location (for example an initial
    /// denial) reports [`Outcome::Denied`] rather than an empty error state.
    pub fn switch(&mut self, name: &str, ctx: &G) -> Result<Outcome, RouteError> {
        let index = self.index(name)?;
        self.pending_switch = None;
        let can_exit = self.router().current_can_exit(ctx);
        if index != self.active && !can_exit {
            self.pending_switch = Some(index);
            self.branches[self.active].router.clear_direction();
            return Ok(Outcome::Blocked);
        }
        self.activate(index, ctx)
    }

    /// Confirms the last blocked branch switch once, rechecking target guards.
    ///
    /// Returns [`Outcome::Unavailable`] when no switch is waiting for
    /// confirmation.
    pub fn confirm_switch(&mut self, ctx: &G) -> Result<Outcome, RouteError> {
        let Some(index) = self.pending_switch.take() else {
            return Ok(Outcome::Unavailable);
        };
        self.activate(index, ctx)
    }

    /// Discards the branch switch waiting for confirmation, if any.
    pub fn cancel_switch(&mut self) {
        self.pending_switch = None;
    }

    /// Serializes the shell's branch snapshots and active branch as JSON.
    ///
    /// Only committed branch histories and the active branch are stored;
    /// pending navigation, pending switches and results are omitted.
    pub fn snapshot(&self) -> Result<String, RouteError> {
        let mut branches = Vec::with_capacity(self.branches.len());
        for branch in &self.branches {
            branches.push(json!({
                "name": branch.name,
                "snapshot": branch.router.snapshot()?,
            }));
        }
        let data = json!({
            "version": SNAPSHOT_VERSION,
            "active": self.active(),
            "branches": branches,
        });
        let serialized = data.to_string();
        if serialized.len() > MAX_SNAPSHOT_BYTES {
            return Err(RouteError::InvalidState);
        }
        Ok(serialized)
    }

    /// Restores a shell snapshot after validating every branch without mutation.
    ///
    /// Rejects malformed data, unsupported versions and snapshots whose branch
    /// names do not exactly match this shell. The active branch's restored
    /// outcome is returned.
    pub fn restore(&mut self, data: &str, ctx: &G) -> Result<Outcome, RouteError> {
        if data.len() > MAX_SNAPSHOT_BYTES {
            return Err(RouteError::InvalidState);
        }
        let root: Value = serde_json::from_str(data).map_err(|_| RouteError::InvalidState)?;
        let object = root.as_object().ok_or(RouteError::InvalidState)?;
        if object.get("version").and_then(Value::as_u64) != Some(SNAPSHOT_VERSION) {
            return Err(RouteError::InvalidState);
        }
        let active_name = object
            .get("active")
            .and_then(Value::as_str)
            .ok_or(RouteError::InvalidState)?;
        let entries = object
            .get("branches")
            .and_then(Value::as_array)
            .ok_or(RouteError::InvalidState)?;
        if entries.len() != self.branches.len() {
            return Err(RouteError::InvalidState);
        }
        let mut pending: Vec<Option<&str>> = vec![None; self.branches.len()];
        for entry in entries {
            let entry = entry.as_object().ok_or(RouteError::InvalidState)?;
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .ok_or(RouteError::InvalidState)?;
            let snapshot = entry
                .get("snapshot")
                .and_then(Value::as_str)
                .ok_or(RouteError::InvalidState)?;
            let index = self.index(name)?;
            if pending[index].replace(snapshot).is_some() {
                return Err(RouteError::InvalidState);
            }
        }
        let active = self.index(active_name)?;
        // Stage every branch before committing any. Each guard decision is
        // evaluated once, even when a later branch rejects its snapshot.
        let prepared = self
            .branches
            .iter()
            .zip(pending)
            .map(|(branch, snapshot)| {
                branch
                    .router
                    .prepare_restore(snapshot.ok_or(RouteError::InvalidState)?, ctx)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut active_outcome = Outcome::Unavailable;
        for (index, (branch, state)) in self.branches.iter_mut().zip(prepared).enumerate() {
            let outcome = branch.router.apply_restore(state);
            if index == active {
                active_outcome = outcome;
            }
        }
        self.active = active;
        self.pending_switch = None;
        Ok(active_outcome)
    }

    fn index(&self, name: &str) -> Result<usize, RouteError> {
        self.branches
            .iter()
            .position(|branch| branch.name.as_str() == name)
            .ok_or(RouteError::InvalidState)
    }

    fn activate(&mut self, index: usize, ctx: &G) -> Result<Outcome, RouteError> {
        self.pending_switch = None;
        let outcome = self.branches[index].router.activate(ctx)?;
        let outcome = if outcome == Outcome::Unavailable
            && self.branches[index].router.location().is_none()
        {
            match self.branches[index].router.screen(ctx) {
                Screen::Pending => Outcome::Pending,
                Screen::Denied => Outcome::Denied,
                _ => Outcome::Unavailable,
            }
        } else {
            outcome
        };
        self.active = index;
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matcher::{Route, RouteState};
    use crate::router::{GuardResult, NavigationDirection};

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

    fn exit_veto(ctx: &Ctx, _: &RouteState) -> bool {
        !ctx.block_exit
    }

    fn routes() -> Vec<Route<Ctx, Pages>> {
        vec![
            Route::new("/", "home"),
            Route::new("/login", "login"),
            Route::new("/settings", "settings")
                .guard(protected_guard)
                .on_exit(exit_veto),
            Route::new("/admin", "admin").guard(admin_guard),
            Route::new("/items/:id", "item"),
        ]
    }

    fn router(initial: &str, ctx: &Ctx) -> Router<Ctx, Pages> {
        Router::new(routes(), initial, ctx).unwrap()
    }

    fn page(router: &Router<Ctx, Pages>, ctx: &Ctx) -> Option<Pages> {
        match router.screen(ctx) {
            Screen::Page(page, _) => Some(*page),
            _ => None,
        }
    }

    #[test]
    fn new_rejects_empty_duplicate_and_unknown_branches() {
        let user = ctx(Session::User);
        assert!(matches!(
            StatefulShell::new(Vec::<(&str, Router<Ctx, Pages>)>::new(), "home", &user),
            Err(RouteError::InvalidState)
        ));
        assert!(matches!(
            StatefulShell::new(
                vec![
                    ("home", router("/", &user)),
                    ("home", router("/items/1", &user)),
                ],
                "home",
                &user,
            ),
            Err(RouteError::InvalidState)
        ));
        assert!(matches!(
            StatefulShell::new(vec![("", router("/", &user))], "", &user),
            Err(RouteError::InvalidState)
        ));
        assert!(matches!(
            StatefulShell::new(vec![("home", router("/", &user))], "missing", &user),
            Err(RouteError::InvalidState)
        ));

        let shell = StatefulShell::new(vec![("home", router("/", &user))], "home", &user).unwrap();
        assert_eq!(shell.active(), "home");
        assert_eq!(shell.router().location(), Some("/"));
    }

    #[test]
    fn new_rechecks_active_guards_with_construction_context() {
        let user = ctx(Session::User);
        let branch = router("/settings", &user);
        let guest = ctx(Session::Guest);
        let shell = StatefulShell::new(vec![("main", branch)], "main", &guest).unwrap();
        assert_eq!(shell.router().location(), Some("/login"));
        assert_eq!(page(shell.router(), &guest), Some("login"));
    }

    #[test]
    fn switch_preserves_independent_branch_histories() {
        let user = ctx(Session::User);
        let mut home = router("/", &user);
        home.push("/items/1", &user).unwrap();
        let mut items = router("/items/2", &user);
        items.push("/items/3", &user).unwrap();
        let mut shell =
            StatefulShell::new(vec![("home", home), ("items", items)], "home", &user).unwrap();

        assert_eq!(shell.switch("items", &user).unwrap(), Outcome::Ready);
        assert_eq!(shell.active(), "items");
        assert_eq!(shell.router().location(), Some("/items/3"));
        assert_eq!(shell.router_mut().back(&user).unwrap(), Outcome::Ready);
        assert_eq!(shell.router().location(), Some("/items/2"));

        assert_eq!(shell.switch("home", &user).unwrap(), Outcome::Ready);
        assert_eq!(shell.active(), "home");
        assert_eq!(shell.router().location(), Some("/items/1"));
        assert_eq!(shell.router_mut().back(&user).unwrap(), Outcome::Ready);
        assert_eq!(shell.router().location(), Some("/"));

        assert_eq!(shell.switch("items", &user).unwrap(), Outcome::Ready);
        assert_eq!(shell.router().location(), Some("/items/2"));
        assert_eq!(
            shell.switch("missing", &user),
            Err(RouteError::InvalidState)
        );
        assert_eq!(shell.active(), "items");
    }

    #[test]
    fn switch_rechecks_guards_and_handles_initial_pending_or_denied() {
        let user = ctx(Session::User);
        let home = router("/", &user);
        let settings = router("/settings", &user);
        let mut shell =
            StatefulShell::new(vec![("home", home), ("settings", settings)], "home", &user)
                .unwrap();
        let guest = ctx(Session::Guest);
        assert_eq!(shell.switch("settings", &guest).unwrap(), Outcome::Ready);
        assert_eq!(shell.active(), "settings");
        assert_eq!(shell.router().location(), Some("/login"));
        assert_eq!(page(shell.router(), &guest), Some("login"));

        let loading = ctx(Session::Loading);
        let pending = router("/settings?tab=1", &loading);
        let mut shell = StatefulShell::new(
            vec![("home", router("/", &loading)), ("settings", pending)],
            "home",
            &loading,
        )
        .unwrap();
        assert_eq!(shell.switch("settings", &user).unwrap(), Outcome::Ready);
        assert_eq!(shell.active(), "settings");
        assert_eq!(shell.router().location(), Some("/settings?tab=1"));
        assert_eq!(page(shell.router(), &user), Some("settings"));

        let admin_ctx = ctx(Session::Admin);
        let admin_branch = router("/admin", &admin_ctx);
        let mut shell = StatefulShell::new(
            vec![("home", router("/", &user)), ("admin", admin_branch)],
            "home",
            &user,
        )
        .unwrap();
        assert_eq!(shell.switch("admin", &user).unwrap(), Outcome::Denied);
        assert_eq!(shell.active(), "admin");
        assert_eq!(shell.router().location(), Some("/admin"));
        assert!(matches!(shell.router().screen(&user), Screen::Denied));

        let denied_initial = router("/admin", &user);
        assert_eq!(denied_initial.location(), None);
        let mut shell = StatefulShell::new(
            vec![("home", router("/", &user)), ("admin", denied_initial)],
            "home",
            &user,
        )
        .unwrap();
        assert_eq!(shell.switch("admin", &user).unwrap(), Outcome::Denied);
        assert_eq!(shell.active(), "admin");
        assert_eq!(shell.router().location(), None);
        assert!(matches!(shell.router().screen(&user), Screen::Denied));
        shell.switch("home", &user).unwrap();
        assert_eq!(shell.switch("admin", &admin_ctx).unwrap(), Outcome::Ready);
        assert_eq!(shell.router().location(), Some("/admin"));
    }

    #[test]
    fn exit_veto_blocks_switch_until_confirmed_or_cancelled() {
        let mut user = ctx(Session::User);
        let home = router("/", &user);
        let settings = router("/settings", &user);
        let mut shell = StatefulShell::new(
            vec![("home", home), ("settings", settings)],
            "settings",
            &user,
        )
        .unwrap();
        user.block_exit = true;

        assert_eq!(shell.switch("home", &user).unwrap(), Outcome::Blocked);
        assert_eq!(shell.active(), "settings");
        shell.cancel_switch();
        assert_eq!(shell.confirm_switch(&user).unwrap(), Outcome::Unavailable);
        assert_eq!(shell.active(), "settings");

        // Switching to the active branch rechecks guards without an exit veto.
        assert_eq!(shell.switch("settings", &user).unwrap(), Outcome::Ready);
        assert_eq!(shell.active(), "settings");

        assert_eq!(shell.switch("home", &user).unwrap(), Outcome::Blocked);
        assert_eq!(shell.confirm_switch(&user).unwrap(), Outcome::Ready);
        assert_eq!(shell.active(), "home");
        assert_eq!(shell.router().location(), Some("/"));
    }

    #[test]
    fn confirmed_switch_rechecks_target_guards() {
        let admin = ctx(Session::Admin);
        let admin_branch = router("/admin", &admin);
        let mut user = ctx(Session::User);
        let settings = router("/settings", &user);
        let mut shell = StatefulShell::new(
            vec![("settings", settings), ("admin", admin_branch)],
            "settings",
            &user,
        )
        .unwrap();
        user.block_exit = true;
        assert_eq!(shell.switch("admin", &user).unwrap(), Outcome::Blocked);
        assert_eq!(shell.active(), "settings");
        assert_eq!(shell.confirm_switch(&user).unwrap(), Outcome::Denied);
        assert_eq!(shell.active(), "admin");
        assert!(matches!(shell.router().screen(&user), Screen::Denied));
    }

    #[test]
    fn snapshot_restore_roundtrip_preserves_branches_and_active() {
        let user = ctx(Session::User);
        let mut home = router("/", &user);
        home.push("/items/1", &user).unwrap();
        let mut items = router("/items/2", &user);
        items.push("/items/3", &user).unwrap();
        let shell =
            StatefulShell::new(vec![("home", home), ("items", items)], "items", &user).unwrap();
        let data = shell.snapshot().unwrap();
        let value: Value = serde_json::from_str(&data).unwrap();
        assert_eq!(value["version"], json!(SNAPSHOT_VERSION));
        assert_eq!(value["active"], json!("items"));
        assert_eq!(value["branches"].as_array().unwrap().len(), 2);

        let mut restored = StatefulShell::new(
            vec![
                ("home", router("/", &user)),
                ("items", router("/items/9", &user)),
            ],
            "home",
            &user,
        )
        .unwrap();
        assert_eq!(restored.restore(&data, &user).unwrap(), Outcome::Ready);
        assert_eq!(restored.active(), "items");
        assert_eq!(restored.router().location(), Some("/items/3"));
        assert_eq!(restored.router_mut().back(&user).unwrap(), Outcome::Ready);
        assert_eq!(restored.router().location(), Some("/items/2"));
        assert_eq!(restored.switch("home", &user).unwrap(), Outcome::Ready);
        assert_eq!(restored.router().location(), Some("/items/1"));
        assert_eq!(restored.router_mut().back(&user).unwrap(), Outcome::Ready);
        assert_eq!(restored.router().location(), Some("/"));
    }

    #[test]
    fn restore_clears_pending_switch_and_rejects_invalid_state_atomically() {
        let mut user = ctx(Session::User);
        let home = router("/", &user);
        let settings = router("/settings", &user);
        let mut shell = StatefulShell::new(
            vec![("home", home), ("settings", settings)],
            "settings",
            &user,
        )
        .unwrap();
        let clean = shell.snapshot().unwrap();
        user.block_exit = true;
        assert_eq!(shell.switch("home", &user).unwrap(), Outcome::Blocked);

        // Restoring succeeds and drops the pending confirmation.
        assert_eq!(shell.restore(&clean, &user).unwrap(), Outcome::Ready);
        assert_eq!(shell.active(), "settings");
        assert_eq!(shell.confirm_switch(&user).unwrap(), Outcome::Unavailable);

        // Navigate the active branch to a distinguishable state.
        user.block_exit = false;
        assert_eq!(shell.switch("home", &user).unwrap(), Outcome::Ready);
        shell.router_mut().push("/items/7", &user).unwrap();
        assert_eq!(shell.router().location(), Some("/items/7"));

        assert_eq!(
            shell.restore("{not json", &user),
            Err(RouteError::InvalidState)
        );
        assert_eq!(shell.active(), "home");
        assert_eq!(shell.router().location(), Some("/items/7"));

        let mut wrong_version: Value = serde_json::from_str(&clean).unwrap();
        wrong_version["version"] = json!(2);
        assert_eq!(
            shell.restore(&wrong_version.to_string(), &user),
            Err(RouteError::InvalidState)
        );

        let mut duplicate: Value = serde_json::from_str(&clean).unwrap();
        duplicate["branches"][1]["name"] = json!("home");
        assert_eq!(
            shell.restore(&duplicate.to_string(), &user),
            Err(RouteError::InvalidState)
        );

        let mut missing: Value = serde_json::from_str(&clean).unwrap();
        missing["branches"].as_array_mut().unwrap().remove(1);
        assert_eq!(
            shell.restore(&missing.to_string(), &user),
            Err(RouteError::InvalidState)
        );

        // The first branch would restore to `/`, but the second branch is
        // invalid; preflight must reject before changing the first branch.
        let mut bad_branch: Value = serde_json::from_str(&clean).unwrap();
        bad_branch["branches"][1]["snapshot"] = json!("garbage");
        assert!(shell.restore(&bad_branch.to_string(), &user).is_err());
        assert_eq!(shell.active(), "home");
        assert_eq!(shell.router().location(), Some("/items/7"));

        // Branch names from another shell are rejected before mutation.
        let mut foreign = StatefulShell::new(
            vec![
                ("home", router("/", &user)),
                ("other", router("/items/1", &user)),
            ],
            "home",
            &user,
        )
        .unwrap();
        assert_eq!(
            foreign.restore(&clean, &user),
            Err(RouteError::InvalidState)
        );
        assert_eq!(foreign.active(), "home");
        assert_eq!(foreign.router().location(), Some("/"));
    }

    #[test]
    fn branch_activation_clears_direction_and_ids_stay_distinct() {
        let user = ctx(Session::User);
        let mut home = router("/", &user);
        let items = router("/", &user);
        assert_ne!(home.page_id(), items.page_id());
        assert_eq!(home.direction(), NavigationDirection::None);

        home.push("/items/1", &user).unwrap();
        assert_eq!(home.direction(), NavigationDirection::Forward);
        let home_page = home.page_id();
        let items_page = items.page_id();
        let mut shell =
            StatefulShell::new(vec![("home", home), ("items", items)], "home", &user).unwrap();
        assert_eq!(shell.router().direction(), NavigationDirection::None);
        assert_eq!(shell.router().page_id(), home_page);

        shell.router_mut().push("/items/2", &user).unwrap();
        assert_eq!(shell.router().direction(), NavigationDirection::Forward);
        assert_eq!(shell.switch("items", &user).unwrap(), Outcome::Ready);
        assert_eq!(shell.router().direction(), NavigationDirection::None);
        assert_eq!(shell.router().page_id(), items_page);

        shell.router_mut().go("/items/3", &user).unwrap();
        assert_eq!(shell.router().direction(), NavigationDirection::Forward);
        assert_eq!(shell.switch("home", &user).unwrap(), Outcome::Ready);
        assert_eq!(shell.router().direction(), NavigationDirection::None);

        shell.router_mut().push("/items/4", &user).unwrap();
        assert_eq!(shell.router().direction(), NavigationDirection::Forward);
        assert_eq!(shell.switch("home", &user).unwrap(), Outcome::Ready);
        assert_eq!(shell.router().direction(), NavigationDirection::None);
    }

    #[test]
    fn shell_restore_issues_fresh_ids_and_clears_direction() {
        let user = ctx(Session::User);
        let mut home = router("/", &user);
        home.push("/items/1", &user).unwrap();
        let old = home.page_id().unwrap();
        let shell = StatefulShell::new(vec![("home", home)], "home", &user).unwrap();
        let saved = shell.snapshot().unwrap();

        let mut restored =
            StatefulShell::new(vec![("home", router("/items/9", &user))], "home", &user).unwrap();
        restored.router_mut().push("/items/8", &user).unwrap();
        assert_eq!(restored.router().direction(), NavigationDirection::Forward);

        assert_eq!(restored.restore(&saved, &user).unwrap(), Outcome::Ready);
        let fresh = restored.router().page_id().unwrap();
        assert_ne!(fresh, old);
        assert_eq!(restored.router().direction(), NavigationDirection::None);
        assert_eq!(restored.router_mut().back(&user).unwrap(), Outcome::Ready);
        let parent = restored.router().page_id().unwrap();
        assert_ne!(parent, fresh);
        assert_eq!(restored.router().direction(), NavigationDirection::Reverse);
        assert_eq!(
            restored.router_mut().forward(&user).unwrap(),
            Outcome::Ready
        );
        assert_eq!(restored.router().page_id(), Some(fresh));
        assert_eq!(restored.router().direction(), NavigationDirection::Forward);
    }

    #[test]
    fn blocked_switch_and_denied_activation_do_not_animate() {
        let mut user = ctx(Session::User);
        let settings = router("/settings", &user);
        let home = router("/", &user);
        let mut shell = StatefulShell::new(
            vec![("home", home), ("settings", settings)],
            "settings",
            &user,
        )
        .unwrap();
        assert_eq!(shell.router().direction(), NavigationDirection::None);
        shell.router_mut().push("/settings?tab=1", &user).unwrap();
        assert_eq!(shell.router().direction(), NavigationDirection::Forward);
        user.block_exit = true;
        assert_eq!(shell.switch("home", &user).unwrap(), Outcome::Blocked);
        assert_eq!(shell.router().direction(), NavigationDirection::None);

        user.block_exit = false;
        let admin = router("/admin", &user);
        let mut shell = StatefulShell::new(
            vec![("home", router("/", &user)), ("admin", admin)],
            "home",
            &user,
        )
        .unwrap();
        assert_eq!(shell.switch("admin", &user).unwrap(), Outcome::Denied);
        assert_eq!(shell.router().direction(), NavigationDirection::None);
    }
}
