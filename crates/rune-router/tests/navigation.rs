use rune_router::{GuardResult, Outcome, Route, RouteError, Router, Screen};

#[test]
fn visiting_a_nested_link_and_popping_preserves_desktop_history() {
    let mut router = Router::new(
        vec![
            Route::new("/", "home"),
            Route::new("/teams/:team", "team").child(Route::new("members/:id", "member")),
        ],
        "/",
        &(),
    )
    .unwrap();
    let member = "/teams/a%2Fb/members/12?tab=roles";
    router.go(member, &()).unwrap();
    assert!(router.can_pop());
    router.pop(&()).unwrap();
    assert_eq!(router.location(), Some("/teams/a%2Fb"));
    let Screen::Page(_, team) = router.screen(&()) else {
        panic!("the encoded parent no longer matches");
    };
    assert_eq!(team.param("team"), Some("a/b"));
    assert!(!router.can_pop());
    router.back(&()).unwrap();
    assert_eq!(router.location(), Some(member));
    assert!(router.can_pop());
    router.back(&()).unwrap();
    assert_eq!(router.location(), Some("/"));
    router.forward(&()).unwrap();
    assert_eq!(router.location(), Some(member));
    router.replace("/unlisted", &()).unwrap();
    assert!(matches!(router.screen(&()), Screen::NotFound(_)));
    assert!(!router.can_go_forward());
    router.pop(&()).unwrap();
    assert_eq!(router.location(), Some("/teams/a%2Fb"));
}

#[derive(PartialEq)]
enum Access {
    Checking,
    Member,
    Admin,
}

#[test]
fn suspended_history_traversal_rechecks_inherited_permissions_before_commit() {
    let mut router = Router::new(
        vec![
            Route::new("/", "home"),
            Route::new("/team", "team")
                .guard(|access, _| match access {
                    Access::Checking => GuardResult::Pending,
                    _ => GuardResult::Allow,
                })
                .child(Route::new("admin", "admin").guard(|access, _| {
                    if *access == Access::Admin {
                        GuardResult::Allow
                    } else {
                        GuardResult::Deny
                    }
                })),
        ],
        "/",
        &Access::Admin,
    )
    .unwrap();
    router.push("/team/admin", &Access::Admin).unwrap();
    router.back(&Access::Admin).unwrap();
    assert_eq!(router.forward(&Access::Checking), Ok(Outcome::Pending));
    assert!(matches!(router.screen(&Access::Checking), Screen::Pending));
    assert_eq!(router.refresh(&Access::Member), Ok(Outcome::Denied));
    assert!(matches!(router.screen(&Access::Member), Screen::Denied));
    assert_eq!(router.location(), Some("/"));
    assert!(router.can_go_forward());
    router.forward(&Access::Admin).unwrap();
    assert_eq!(router.location(), Some("/team/admin"));
    assert!(matches!(router.screen(&Access::Member), Screen::Denied));
    router.pop(&Access::Member).unwrap();
    assert_eq!(router.location(), Some("/"));
}

#[test]
fn invalid_redirects_leave_the_committed_stack_and_forward_branch_intact() {
    let mut router = Router::new(
        vec![
            Route::new("/", "home"),
            Route::new("/next", "next"),
            Route::new("/bad", "bad").guard(|_, _| GuardResult::Login("//other.host".into())),
            Route::new("/loop", "loop").guard(|_, _| GuardResult::Redirect("/loop".into())),
        ],
        "/",
        &(),
    )
    .unwrap();
    router.push("/next", &()).unwrap();
    router.back(&()).unwrap();
    assert!(matches!(
        router.go("/bad", &()),
        Err(RouteError::InvalidLocation(_))
    ));
    assert_eq!(router.go("/loop", &()), Err(RouteError::RedirectLoop));
    assert_eq!(router.location(), Some("/"));
    assert!(!router.can_pop());
    router.forward(&()).unwrap();
    assert_eq!(router.location(), Some("/next"));
}
