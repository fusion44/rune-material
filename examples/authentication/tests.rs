use super::*;
use rune::{Env, Runtime};
use rune_router::Outcome;

fn runtime(scene: fn(&mut State)) -> Runtime<State> {
    let mut state = init();
    scene(&mut state);
    let mut rt = Runtime::new(state, view, (1040.0, 760.0), Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("missing control {key:?}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    rt.frame(1.0);
}

fn text_of(rt: &Runtime<State>, key: &str) -> String {
    rt.elements()
        .into_iter()
        .find(|element| !element.exiting && element.key.as_deref() == Some(key))
        .and_then(|element| element.text)
        .unwrap_or_else(|| panic!("missing text element {key:?}"))
}

fn is_disabled(rt: &Runtime<State>, key: &str) -> bool {
    let tree = rt.accessibility_json();
    let mut nodes = vec![&tree];
    while let Some(node) = nodes.pop() {
        if node["key"] == key {
            return node["states"]
                .as_array()
                .is_some_and(|states| states.iter().any(|s| s == "disabled"));
        }
        if let Some(children) = node["children"].as_array() {
            nodes.extend(children);
        }
    }
    panic!("missing accessible control {key}");
}

#[test]
fn pending_scene_restores_saved_admin_session_and_reload_returns_to_loading() {
    let mut rt = runtime(scene_pending);
    assert!(rt.find("pending-screen").is_some());
    assert!(rt.find("restore-progress").is_some());
    assert!(rt.find("admin-panel").is_none());
    assert!(rt.find("dashboard").is_none());
    assert!(rt.find("login-card").is_none());
    assert!(rt.find("private-draft").is_none());
    assert!(rt.find("private-cache").is_none());
    assert!(rt.find("logout").is_none());

    click(&mut rt, "restore-now");
    assert_eq!(rt.state.router.location(), Some(ADMIN));
    assert_eq!(rt.state.policy.session, Session::Admin);
    assert!(rt.find("admin-panel").is_some());
    assert!(rt.find("pending-screen").is_none());
    assert_eq!(text_of(&rt, "admin-section"), "Section: roles");

    // The reload control drops back to the simulated loading state.
    let (x, y) = rt.find("reload-demo").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(rt.find("pending-screen").is_some());
    assert!(rt.find("admin-panel").is_none());
    assert!(rt.find("private-cache").is_none());

    // Poll restores the app-owned saved role after the simulated delay.
    rt.frame(1.0);
    assert_eq!(rt.state.router.location(), Some(ADMIN));
    assert!(rt.find("admin-panel").is_some());
    assert!(rt.find("pending-screen").is_none());
}

#[test]
fn guest_admin_login_resumes_intended_path_and_query() {
    let mut rt = runtime(scene_login);
    assert!(rt.find("login-card").is_some());
    assert!(rt.find("dashboard").is_none());
    assert!(rt.find("admin-panel").is_none());
    assert!(rt.find("role-member").is_some());
    assert!(rt.find("role-admin").is_some());
    assert_eq!(text_of(&rt, "intended-destination"), ADMIN);

    click(&mut rt, "role-admin");
    assert_eq!(rt.state.login_role, Role::Admin);
    click(&mut rt, "sign-in");

    assert_eq!(rt.state.router.location(), Some(ADMIN));
    assert_eq!(rt.state.policy.session, Session::Admin);
    assert_eq!(rt.state.saved_role, Some(Role::Admin));
    assert!(rt.find("login-card").is_none());
    assert!(rt.find("admin-panel").is_some());
    assert_eq!(text_of(&rt, "admin-section"), "Section: roles");
    assert!(text_of(&rt, "admin-location").contains(ADMIN));
}

#[test]
fn guest_member_login_falls_back_when_remembered_admin_child_is_forbidden() {
    let mut rt = runtime(scene_login);
    assert_eq!(rt.state.login_role, Role::Member);

    click(&mut rt, "sign-in");

    assert_eq!(rt.state.policy.session, Session::Member);
    assert_eq!(rt.state.saved_role, Some(Role::Member));
    assert_eq!(rt.state.router.location(), Some(FALLBACK));
    assert!(rt.find("dashboard").is_some());
    assert!(rt.find("admin-panel").is_none());
    assert!(rt.find("login-card").is_none());
}

#[test]
fn member_denied_admin_child_hides_private_ui_and_offers_recovery() {
    let mut rt = runtime(scene_dashboard);
    assert!(rt.find("dashboard").is_some());
    assert!(rt.find("private-draft").is_some());
    let before = rt.state.router.location().map(str::to_owned);

    click(&mut rt, "nav-admin");
    assert_eq!(rt.state.router.location().map(str::to_owned), before);
    assert!(rt.find("denied-screen").is_some());
    assert!(rt.find("dashboard").is_none());
    assert!(rt.find("admin-panel").is_none());
    assert!(rt.find("private-draft").is_none());
    assert!(rt.find("private-cache").is_none());
    assert!(rt.find("nav-admin").is_none());
    assert!(!rt.state.router.can_go_back());

    click(&mut rt, "denied-back");
    assert_eq!(rt.state.router.location(), Some(DASHBOARD));
    assert!(rt.find("dashboard").is_some());
    assert!(rt.find("denied-screen").is_none());

    click(&mut rt, "open-admin");
    assert_eq!(rt.state.router.location(), Some(DASHBOARD));
    assert!(rt.find("denied-screen").is_some());
    assert!(rt.find("dashboard").is_none());
}

#[test]
fn admin_shell_navigates_parent_and_child_and_back_restores_dashboard() {
    let mut rt = runtime(scene_admin);
    assert!(rt.find("admin-panel").is_some());
    assert_eq!(text_of(&rt, "admin-section"), "Section: roles");
    assert!(rt.find("nav-dashboard").is_some());

    click(&mut rt, "nav-dashboard");
    assert_eq!(rt.state.router.location(), Some(DASHBOARD));
    assert!(rt.find("dashboard").is_some());
    assert!(rt.find("admin-panel").is_none());
    assert!(text_of(&rt, "dashboard-location").contains(DASHBOARD));

    click(&mut rt, "nav-admin");
    assert_eq!(rt.state.router.location(), Some(ADMIN));
    assert!(rt.find("admin-panel").is_some());
    assert!(rt.state.router.can_go_back());

    click(&mut rt, "history-back");
    assert_eq!(rt.state.router.location(), Some(DASHBOARD));
    assert!(rt.find("dashboard").is_some());
    assert!(rt.find("admin-panel").is_none());
}

#[test]
fn expiry_conceals_private_ui_and_login_resumes_intended_query() {
    let mut rt = runtime(scene_admin);
    assert!(rt.find("admin-panel").is_some());
    assert!(rt.find("private-cache").is_some());

    click(&mut rt, "expire-session");

    assert_eq!(rt.state.policy.session, Session::Guest);
    assert_eq!(rt.state.saved_role, None);
    assert_eq!(rt.state.router.location(), Some(LOGIN));
    assert!(rt.state.private_draft.text.is_empty());
    assert_eq!(rt.state.private_cache, 0);
    assert!(rt.find("login-card").is_some());
    assert!(rt.find("admin-panel").is_none());
    assert!(rt.find("dashboard").is_none());
    assert!(rt.find("private-draft").is_none());
    assert!(rt.find("private-cache").is_none());
    assert!(rt.find("logout").is_none());
    assert!(text_of(&rt, "login-notice").contains("Session expired"));
    assert_eq!(text_of(&rt, "intended-destination"), ADMIN);

    click(&mut rt, "role-admin");
    click(&mut rt, "sign-in");

    assert_eq!(rt.state.router.location(), Some(ADMIN));
    assert_eq!(rt.state.policy.session, Session::Admin);
    assert!(rt.find("admin-panel").is_some());
    assert_eq!(text_of(&rt, "admin-section"), "Section: roles");
    assert_eq!(rt.state.private_cache, 0);
    assert!(rt.state.private_draft.text.is_empty());
}

#[test]
fn logout_clears_private_data_resets_history_and_blocks_back() {
    let mut rt = runtime(scene_admin);
    click(&mut rt, "nav-dashboard");
    assert!(rt.find("dashboard").is_some());
    assert!(rt.find("private-draft").is_some());
    click(&mut rt, "nav-admin");
    assert!(rt.find("admin-panel").is_some());
    assert!(rt.state.router.can_go_back());

    click(&mut rt, "logout");

    assert_eq!(rt.state.policy.session, Session::Guest);
    assert_eq!(rt.state.saved_role, None);
    assert_eq!(rt.state.router.location(), Some(LOGIN));
    assert!(rt.state.private_draft.text.is_empty());
    assert_eq!(rt.state.private_cache, 0);
    assert!(rt.find("login-card").is_some());
    assert!(rt.find("dashboard").is_none());
    assert!(rt.find("admin-panel").is_none());
    assert!(rt.find("private-draft").is_none());
    assert!(rt.find("private-cache").is_none());
    assert!(rt.find("logout").is_none());
    assert!(text_of(&rt, "login-notice").contains("Signed out"));
    assert!(!rt.state.router.can_go_back());
    assert!(!rt.state.router.can_go_forward());
    assert!(!rt.state.router.can_pop());
    assert!(is_disabled(&rt, "history-back"));
    assert!(is_disabled(&rt, "history-forward"));

    // Explicit Back after logout is unavailable and leaves the login screen intact.
    rt.update_if(|s, _| {
        let policy = s.policy;
        let outcome = s.router.back(&policy).unwrap();
        assert_eq!(outcome, Outcome::Unavailable);
        true
    });
    rt.frame(0.0);
    rt.frame(1.0);
    assert_eq!(rt.state.router.location(), Some(LOGIN));
    assert!(rt.find("login-card").is_some());
    assert!(rt.find("dashboard").is_none());
    assert!(rt.find("admin-panel").is_none());
    assert!(rt.find("private-draft").is_none());

    // Signing in again starts with an empty private workspace.
    click(&mut rt, "sign-in");
    assert_eq!(rt.state.router.location(), Some(FALLBACK));
    assert!(rt.find("dashboard").is_some());
    assert_eq!(rt.state.private_draft.text, "");
    assert_eq!(rt.state.private_cache, 0);
}

#[test]
fn denied_scene_shows_no_private_ui_and_returns_to_dashboard() {
    let mut rt = runtime(scene_denied);
    assert_eq!(rt.state.router.location(), Some(DASHBOARD));
    assert!(rt.find("denied-screen").is_some());
    assert!(rt.find("dashboard").is_none());
    assert!(rt.find("private-draft").is_none());
    assert!(rt.find("private-cache").is_none());
    assert!(!rt.state.router.can_go_back());

    click(&mut rt, "denied-back");
    assert_eq!(rt.state.router.location(), Some(DASHBOARD));
    assert!(rt.find("dashboard").is_some());
    assert!(rt.find("denied-screen").is_none());
    assert!(rt.find("private-draft").is_some());

    click(&mut rt, "nav-admin");
    assert!(rt.find("denied-screen").is_some());
    click(&mut rt, "denied-logout");
    assert_eq!(rt.state.router.location(), Some(LOGIN));
    assert_eq!(rt.state.policy.session, Session::Guest);
    assert!(rt.state.private_draft.text.is_empty());
    assert!(rt.find("login-card").is_some());
    assert!(rt.find("denied-screen").is_none());
}
