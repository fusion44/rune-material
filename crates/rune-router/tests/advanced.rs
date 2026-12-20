use rune_router::{GuardResult, Outcome, Route, Router, Screen, StatefulShell};

#[derive(Default)]
struct Policy {
    dirty: bool,
    revoked: bool,
    loading: bool,
}

fn workspace(policy: &Policy) -> StatefulShell<Policy, &'static str, String> {
    let editor = Router::new_with_results(
        vec![
            Route::new("/login", "login"),
            Route::new("/files", "files")
                .guard(|p: &Policy, _| {
                    if p.loading {
                        GuardResult::Pending
                    } else if p.revoked {
                        GuardResult::Login("/login".into())
                    } else {
                        GuardResult::Allow
                    }
                })
                .child(Route::new(":id", "editor").on_exit(|p, _| !p.dirty)),
        ],
        "/files",
        policy,
    )
    .unwrap();
    let settings = Router::new_with_results(
        vec![Route::new("/settings", "settings").child(Route::new("appearance", "appearance"))],
        "/settings",
        policy,
    )
    .unwrap();
    StatefulShell::new(
        vec![("files", editor), ("settings", settings)],
        "files",
        policy,
    )
    .unwrap()
}

#[test]
fn branch_restore_rechecks_access_and_keeps_each_history_cursor() {
    let mut policy = Policy::default();
    let mut shell = workspace(&policy);
    shell
        .router_mut()
        .push("/files/42?tab=notes", &policy)
        .unwrap();
    shell.switch("settings", &policy).unwrap();
    shell
        .router_mut()
        .go("/settings/appearance", &policy)
        .unwrap();
    shell.router_mut().back(&policy).unwrap();
    let saved = shell.snapshot().unwrap();

    let mut restored = workspace(&policy);
    policy.revoked = true;
    restored.restore(&saved, &policy).unwrap();
    assert_eq!(restored.active(), "settings");
    assert_eq!(restored.router().location(), Some("/settings"));
    assert!(restored.router().can_go_forward());
    restored.switch("files", &policy).unwrap();
    assert!(matches!(
        restored.router().screen(&policy),
        Screen::Page(&"login", _)
    ));
    policy.revoked = false;
    restored.router_mut().resume_or("/files", &policy).unwrap();
    assert_eq!(restored.router().location(), Some("/files/42?tab=notes"));
    restored.switch("settings", &policy).unwrap();
    restored.router_mut().forward(&policy).unwrap();
    assert_eq!(restored.router().location(), Some("/settings/appearance"));
}

#[test]
fn exit_confirmation_cannot_authorize_a_revoked_result_recipient() {
    let mut policy = Policy::default();
    let mut shell = workspace(&policy);
    let router = shell.router_mut();
    router.push("/files/42", &policy).unwrap();
    policy.dirty = true;
    assert_eq!(
        router.pop_with("secret".into(), &policy),
        Ok(Outcome::Blocked)
    );
    assert!(router.has_blocked_exit());
    assert_eq!(router.take_result(), None);
    policy.revoked = true;
    router.confirm_exit(&policy).unwrap();
    assert_eq!(router.location(), Some("/login"));
    assert_eq!(router.take_result(), None);
    assert!(!router.has_blocked_exit());
}

#[test]
fn suspended_pop_waits_for_permission_and_confirmation_before_delivering_once() {
    let mut policy = Policy::default();
    let mut shell = workspace(&policy);
    let router = shell.router_mut();
    router.push("/files/42", &policy).unwrap();
    policy.loading = true;
    assert_eq!(
        router.pop_with("draft".into(), &policy),
        Ok(Outcome::Pending)
    );
    assert_eq!(router.take_result(), None);
    policy.loading = false;
    policy.dirty = true;
    assert_eq!(router.refresh(&policy), Ok(Outcome::Blocked));
    assert_eq!(router.take_result(), None);
    assert_eq!(router.confirm_exit(&policy), Ok(Outcome::Ready));
    assert_eq!(router.location(), Some("/files"));
    assert_eq!(router.take_result().as_deref(), Some("draft"));
    assert_eq!(router.take_result(), None);
    router.back(&policy).unwrap();
    router.forward(&Policy::default()).unwrap();
    assert_eq!(router.take_result(), None);
}
