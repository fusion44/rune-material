#![cfg(feature = "rune")]

use rune::{Cx, El, Env, Runtime, col, text};
use rune_router::{GuardResult, Page, Route, RouteState, Router};

struct State {
    signed_in: bool,
    router: Router<bool, Page<State>>,
}

fn login(_: &State, _: &RouteState) -> El {
    text("Sign in").key("login").on_press(|s: &mut State| {
        s.signed_in = true;
        s.router.resume_or("/projects", &s.signed_in).unwrap();
    })
}

fn project(s: &State, route: &RouteState) -> El {
    assert!(s.signed_in, "private builder ran before authentication");
    let id = route.param("id").unwrap();
    let tab = route.query("tab").unwrap();
    col()
        .key("project")
        .child(text(format!("{id}: {tab}")))
        .child(text("Sign out").key("logout").on_press(|s: &mut State| {
            s.signed_in = false;
            s.router.reset("/login", &s.signed_in).unwrap();
        }))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    s.router.build_in(s, &s.signed_in, |_, route, child| {
        if route.path() == "/login" {
            child
        } else {
            col().key("private-shell").child(child)
        }
    })
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    rt.frame(1.0);
}

#[test]
fn login_restores_a_guarded_child_and_logout_removes_private_navigation() {
    let routes: Vec<Route<bool, Page<State>>> = vec![
        Route::new("/login", login),
        Route::<bool, Page<State>>::new("/projects", |_, _| text("Projects"))
            .guard(|signed_in: &bool, _| {
                if *signed_in {
                    GuardResult::Allow
                } else {
                    GuardResult::Login("/login".into())
                }
            })
            .child(Route::new(":id", project)),
    ];
    let target = "/projects/42?tab=members";
    let state = State {
        signed_in: false,
        router: Router::new(routes, target, &false).unwrap(),
    };
    let mut rt = Runtime::new(state, view, (400.0, 300.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("project").is_none());
    click(&mut rt, "login");
    assert_eq!(rt.state.router.location(), Some(target));
    assert!(rt.find("private-shell").is_some());
    assert!(rt.find("project").is_some());
    assert!(rt.find("login").is_none());

    // Rebuilding with revoked access must be safe even before refresh runs.
    rt.update_if(|s, _| {
        s.signed_in = false;
        true
    });
    rt.frame(0.0);
    assert!(rt.find("project").is_none());
    assert!(rt.find("private-shell").is_none());
    rt.update_if(|s, _| {
        s.signed_in = true;
        s.router.refresh(&s.signed_in).unwrap();
        true
    });
    rt.frame(0.0);
    click(&mut rt, "logout");
    assert!(rt.find("login").is_some());
    assert!(rt.find("project").is_none());
    assert!(!rt.state.router.can_go_back());
    assert!(!rt.state.router.can_go_forward());
    assert!(!rt.state.router.can_pop());
}
