use super::*;
use rune::{Env, Mods, Runtime};
use rune_router::Screen;

fn runtime(size: (f32, f32), scene: fn(&mut State)) -> Runtime<State> {
    let mut s = init();
    scene(&mut s);
    let mut rt = Runtime::new(s, view, size, Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    rt.frame(1.0);
    rt
}

fn step(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    rt.frame(1.0);
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is mounted"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    step(rt);
}

fn click_at(rt: &mut Runtime<State>, x: f32, y: f32) {
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    step(rt);
}

fn press(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    step(rt);
}

fn mouse_button(rt: &mut Runtime<State>, target: &str, button: PointerButton) {
    let (x, y) = rt
        .find(target)
        .unwrap_or_else(|| panic!("{target} is mounted"));
    rt.button_down(x, y, button);
    rt.button_up(x, y, button);
    step(rt);
}

fn open_drawer(rt: &mut Runtime<State>) {
    assert!(!rt.state.drawer_open);
    click(rt, "open-drawer");
    step(rt);
    assert!(rt.state.drawer_open);
    assert!(rt.find("drawer").is_some());
}

fn section_of(rt: &Runtime<State>) -> Section {
    match rt.state.router.screen(&rt.state.policy) {
        Screen::Page(_, route) => section_for(route),
        _ => panic!("expected a matched page"),
    }
}

#[test]
fn rail_switches_destinations_and_selection_follows_match() {
    let mut rt = runtime((960.0, 680.0), scene_home);
    assert!(rt.find("rail").is_some());
    assert!(rt.find("open-drawer").is_none());
    assert_eq!(section_of(&rt), Section::Home);
    assert!(rt.find("home-page").is_some());

    click(&mut rt, "rail-projects");
    assert_eq!(rt.state.router.location(), Some("/projects"));
    assert!(rt.find("projects-page").is_some());
    assert_eq!(section_of(&rt), Section::Projects);

    click(&mut rt, "open-orbit");
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));
    assert!(rt.find("project-page").is_some());
    assert_eq!(section_of(&rt), Section::Projects);

    click(&mut rt, "rail-notes");
    assert_eq!(rt.state.router.location(), Some("/notes"));
    assert!(rt.find("notes-page").is_some());
    assert_eq!(section_of(&rt), Section::Notes);

    click(&mut rt, "rail-home");
    assert_eq!(rt.state.router.location(), Some("/"));
    assert_eq!(section_of(&rt), Section::Home);
}

#[test]
fn nested_page_pops_and_history_buttons_restore_visits() {
    let mut rt = runtime((960.0, 680.0), scene_home);
    click(&mut rt, "rail-projects");
    click(&mut rt, "open-orbit");
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));
    assert!(rt.state.router.can_pop());
    assert!(rt.state.router.can_go_back());

    click(&mut rt, "pop-page");
    assert_eq!(rt.state.last_project, Some("Orbit"));
    assert!(rt.find("last-project").is_some());
    assert_eq!(rt.state.router.take_result(), None);
    assert_eq!(rt.state.router.location(), Some("/projects"));
    assert!(!rt.state.router.can_pop());
    assert!(rt.state.router.can_go_back());
    assert!(!rt.state.router.can_go_forward());

    click(&mut rt, "history-back");
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));
    assert!(rt.state.router.can_go_forward());
    assert!(rt.state.router.can_pop());

    click(&mut rt, "history-forward");
    assert_eq!(rt.state.router.location(), Some("/projects"));
    assert!(!rt.state.router.can_pop());
    assert!(!rt.state.router.can_go_forward());
}

#[test]
fn drawer_dismisses_before_history_and_selection_closes_it() {
    let mut rt = runtime((480.0, 760.0), scene_detail);
    assert!(rt.find("rail").is_none());
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));
    assert_eq!(section_of(&rt), Section::Projects);

    open_drawer(&mut rt);
    step(&mut rt);
    let ([x, y, w, h], _) = rt.presented("scrim").unwrap();
    assert!(
        x.abs() < 0.1 && y.abs() < 0.1 && (w - 480.0).abs() < 0.5 && (h - 760.0).abs() < 0.5,
        "scrim fills window: {x} {y} {w} {h}"
    );
    press(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.drawer_open);
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));

    open_drawer(&mut rt);
    mouse_button(&mut rt, "drawer-projects", PointerButton::Back);
    assert!(!rt.state.drawer_open);
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));

    open_drawer(&mut rt);
    click_at(&mut rt, 450.0, 120.0);
    assert!(!rt.state.drawer_open);
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));

    open_drawer(&mut rt);
    click(&mut rt, "drawer-notes");
    assert!(!rt.state.drawer_open);
    assert_eq!(rt.state.router.location(), Some("/notes"));
    assert_eq!(section_of(&rt), Section::Notes);

    open_drawer(&mut rt);
    press(
        &mut rt,
        Key::Left,
        Mods {
            alt: true,
            ..Mods::default()
        },
    );
    assert!(!rt.state.drawer_open);
    assert_eq!(rt.state.router.location(), Some("/notes"));

    press(
        &mut rt,
        Key::Left,
        Mods {
            alt: true,
            ..Mods::default()
        },
    );
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));
    assert!(rt.state.router.can_go_forward());

    press(
        &mut rt,
        Key::Right,
        Mods {
            alt: true,
            ..Mods::default()
        },
    );
    assert_eq!(rt.state.router.location(), Some("/notes"));
}

#[test]
fn history_shortcuts_and_mouse_buttons_follow_router_history() {
    let mut rt = runtime((960.0, 680.0), scene_detail);
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));
    assert!(rt.state.router.can_go_back());

    mouse_button(&mut rt, "project-page", PointerButton::Back);
    assert_eq!(rt.state.router.location(), Some("/projects"));
    assert!(rt.state.router.can_go_forward());

    mouse_button(&mut rt, "projects-page", PointerButton::Forward);
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));
    assert!(!rt.state.router.can_go_forward());

    press(&mut rt, Key::Left, Mods::default());
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));

    press(&mut rt, Key::BrowserBack, Mods::default());
    assert_eq!(rt.state.router.location(), Some("/projects"));
    press(&mut rt, Key::BrowserForward, Mods::default());
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));

    press(
        &mut rt,
        Key::Left,
        Mods {
            alt: true,
            ..Mods::default()
        },
    );
    assert_eq!(rt.state.router.location(), Some("/projects"));
    press(
        &mut rt,
        Key::Right,
        Mods {
            alt: true,
            ..Mods::default()
        },
    );
    assert_eq!(rt.state.router.location(), Some("/projects/orbit"));
}

#[test]
fn external_links_require_the_demo_origin_and_keep_the_query() {
    let mut rt = runtime((480.0, 760.0), scene_drawer);
    rt.update_if(|s, tx| {
        on_open_url(s, "rune-nav://app.invalid/projects/atlas", tx);
        true
    });
    step(&mut rt);
    assert!(rt.state.drawer_open);
    assert_eq!(rt.state.router.location(), Some("/"));
    rt.update_if(|s, tx| {
        on_open_url(s, "rune-nav://app/projects/atlas?tab=files", tx);
        true
    });
    step(&mut rt);
    assert!(!rt.state.drawer_open);
    assert_eq!(
        rt.state.router.location(),
        Some("/projects/atlas?tab=files")
    );
    assert!(rt.find("project-page").is_some());
    assert_eq!(section_of(&rt), Section::Projects);
    press(&mut rt, Key::BrowserBack, Mods::default());
    assert_eq!(rt.state.router.location(), Some("/"));
}

#[test]
fn shell_switches_between_rail_and_compact_menu() {
    let mut rt = runtime((480.0, 760.0), scene_home);
    assert!(rt.find("rail").is_none());
    assert!(rt.find("open-drawer").is_some());

    rt.set_viewport((960.0, 680.0), 1.0);
    step(&mut rt);
    assert!(rt.find("rail").is_some());
    assert!(rt.find("open-drawer").is_none());

    rt.set_viewport((480.0, 760.0), 1.0);
    step(&mut rt);
    assert!(rt.find("rail").is_none());
    assert!(rt.find("open-drawer").is_some());
}

#[test]
fn destinations_follow_the_same_visit_across_breakpoints_and_safe_areas() {
    let mut rt = runtime((420.0, 780.0), scene_home);
    rt.set_safe_area([24.0, 0.0, 32.0, 0.0]);
    step(&mut rt);
    let ([_, y, _, h], _) = rt.presented("bar-projects").unwrap();
    assert!(y > 600.0 && y + h <= 748.5, "bottom inset: {y} + {h}");
    click(&mut rt, "bar-projects");
    let id = rt.state.page_id();
    rt.set_safe_area([0.0; 4]);
    for (width, control) in [
        (599.0, "bar-projects"),
        (600.0, "rail-projects"),
        (1199.0, "rail-projects"),
        (1200.0, "panel-projects"),
    ] {
        rt.set_viewport((width, 780.0), 1.0);
        step(&mut rt);
        assert!(rt.find(control).is_some(), "{control} at {width}");
        assert_eq!(rt.state.page_id(), id);
        assert!(rt.find("projects-page").is_some());
    }
    click(&mut rt, "panel-notes");
    assert_eq!(rt.state.router.location(), Some("/notes"));
    click(&mut rt, "history-back");
    assert_eq!(rt.state.page_id(), id);
}

#[test]
fn project_container_hands_over_in_both_directions_unless_motion_is_reduced() {
    for reduced in [false, true] {
        let mut rt = runtime((960.0, 720.0), scene_projects);
        rt.set_system_reduced_motion(reduced);
        step(&mut rt);
        for key in ["open-orbit", "pop-page"] {
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.0);
            let flights = rt.matched_handovers();
            assert_eq!(flights.len(), usize::from(!reduced), "{key}: {flights:?}");
            step(&mut rt);
        }
        assert!(rt.find("projects-page").is_some());
    }
}

#[test]
fn popping_to_a_scrolled_project_grid_restores_the_original_control() {
    let mut rt = runtime((420.0, 540.0), scene_projects);
    let page = rt.state.page_id();
    rt.update_if(|_, tx| {
        tx.focus("open-harbor", true);
        tx.scroll_into_view_in(format!("outlet-{page}"), "open-harbor");
        tx.instant();
        true
    });
    step(&mut rt);
    let control = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("open-harbor"))
            .unwrap()
    };
    let before = control(&rt);
    assert!(before.focused && before.scrolled[1] > 0.0);
    press(&mut rt, Key::Text(" ".into()), Mods::default());
    assert_eq!(rt.state.router.location(), Some("/projects/harbor"));
    click(&mut rt, "pop-page");
    step(&mut rt);
    assert_eq!(rt.state.page_id(), page);
    let after = control(&rt);
    assert!(after.focused);
    assert!((before.scrolled[1] - after.scrolled[1]).abs() < 1.0);
}

#[test]
fn scenes_present_home_detail_and_modal_drawer() {
    {
        let rt = runtime((960.0, 680.0), scene_home);
        assert_eq!(rt.state.router.location(), Some("/"));
        assert!(!rt.state.drawer_open);
        assert!(rt.find("home-page").is_some());
        assert!(!rt.state.router.can_go_back());
        assert!(!rt.state.router.can_go_forward());
    }
    {
        let rt = runtime((960.0, 680.0), scene_detail);
        assert_eq!(rt.state.router.location(), Some("/projects/orbit"));
        assert!(rt.state.router.can_pop());
        assert!(rt.state.router.can_go_back());
        assert!(!rt.state.router.can_go_forward());
        assert!(rt.find("project-page").is_some());
    }
    let mut rt = runtime((960.0, 680.0), scene_drawer);
    assert!(rt.state.drawer_open);
    assert_eq!(rt.state.router.location(), Some("/"));
    assert!(rt.find("drawer").is_some());
    assert!(rt.find("sheet").is_some());
    assert!(rt.find("scrim").is_some());
    // The modal scrim blocks the rail behind it; an outside press dismisses the drawer only.
    click_at(&mut rt, 900.0, 120.0);
    assert!(!rt.state.drawer_open);
    assert_eq!(rt.state.router.location(), Some("/"));
    click(&mut rt, "rail-projects");
    assert_eq!(rt.state.router.location(), Some("/projects"));
}
