use super::*;
use crate::Theme;
use crate::components::icons::{DRAFT, FOLDER};
use crate::components::navigation_drawer::NavigationDrawer;
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, col, el, text};

struct State {
    theme: Theme,
    selected: usize,
    panel_selected: usize,
    bar_presses: usize,
    panel_presses: usize,
    bottom_inset: f32,
}

impl State {
    fn new() -> Self {
        Self {
            theme: Theme::light(),
            selected: 0,
            panel_selected: 0,
            bar_presses: 0,
            panel_presses: 0,
            bottom_inset: 0.0,
        }
    }
}

fn info<S>(rt: &Runtime<S>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .expect("element")
}

fn a11y<'a>(v: &'a rune::rune_json::Value, key: &str) -> Option<&'a rune::rune_json::Value> {
    if v["key"] == key {
        return Some(v);
    }
    v["children"].as_array()?.iter().find_map(|c| a11y(c, key))
}

fn focused_key<S>(rt: &Runtime<S>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .and_then(|e| e.key)
}

fn bar_view(s: &State, _: &mut Cx<State>) -> El {
    let t = &s.theme;
    let bar = NavigationBar::new()
        .item(
            NavigationBar::destination(t, "Home", &FOLDER, s.selected == 0)
                .key("bar-home")
                .on_press(|s: &mut State| {
                    s.selected = 0;
                    s.bar_presses += 1;
                }),
        )
        .item(
            NavigationBar::destination(t, "Notes", &DRAFT, s.selected == 1)
                .key("bar-notes")
                .on_press(|s: &mut State| {
                    s.selected = 1;
                    s.bar_presses += 1;
                }),
        )
        .bottom_inset(s.bottom_inset)
        .build(t)
        .key("bar");
    el().w(400.0)
        .h(300.0)
        .child(col().w_full().h_full().justify_end().child(bar))
}

fn bar_runtime(bottom_inset: f32) -> Runtime<State> {
    let mut state = State::new();
    state.bottom_inset = bottom_inset;
    let mut rt = Runtime::new(state, bar_view, (400.0, 300.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

#[test]
fn layout_breakpoints_follow_material_widths() {
    assert_eq!(NavigationLayout::for_width(0.0), NavigationLayout::Bar);
    assert_eq!(NavigationLayout::for_width(599.9), NavigationLayout::Bar);
    assert_eq!(NavigationLayout::for_width(600.0), NavigationLayout::Rail);
    assert_eq!(NavigationLayout::for_width(1199.9), NavigationLayout::Rail);
    assert_eq!(
        NavigationLayout::for_width(1200.0),
        NavigationLayout::Drawer
    );
    assert_eq!(
        NavigationLayout::for_width(1920.0),
        NavigationLayout::Drawer
    );
    assert_eq!(NavigationLayout::for_width(f32::NAN), NavigationLayout::Bar);
}

#[test]
fn bar_lays_out_destinations_and_reserves_bottom_safe_area() {
    let plain = bar_runtime(0.0);
    let ([_, _, _, plain_h], _) = plain.presented("bar").unwrap();
    assert_eq!(plain_h, 80.0);

    let rt = bar_runtime(24.0);
    let ([bx, by, bw, bh], _) = rt.presented("bar").unwrap();
    assert_eq!(
        (bx, bw, bh),
        (0.0, 400.0, 104.0),
        "80 pt bar plus 24 pt inset"
    );
    assert!(
        (by + bh - 300.0).abs() < 0.5,
        "bar sits at the bottom: {by}+{bh}"
    );

    let ([hx, hy, hw, hh], _) = rt.presented("bar-home").unwrap();
    let ([nx, _, nw, _], _) = rt.presented("bar-notes").unwrap();
    assert_eq!(
        (hw, nw),
        (200.0, 200.0),
        "destinations share bar width equally"
    );
    assert!((hx).abs() < 0.5);
    assert!((nx - 200.0).abs() < 0.5);
    assert_eq!(hh, 64.0);
    let content_bottom = by + 80.0;
    assert!(
        hy + hh <= content_bottom + 0.5,
        "destination stays above the bottom inset: {} + {} vs {}",
        hy,
        hh,
        content_bottom
    );
    assert_eq!(
        info(&rt, "bar").fill.hex(),
        rt.state.theme.color.surface_container.hex()
    );
}

#[test]
fn destination_presses_through_pointer_and_keyboard() {
    let mut rt = bar_runtime(0.0);
    let (x, y) = rt.find("bar-notes").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert_eq!((rt.state.selected, rt.state.bar_presses), (1, 1));

    let mut rt = bar_runtime(0.0);
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("bar-home"));
    rt.key(KeyEvent {
        key: Key::Text(" ".into()),
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert_eq!((rt.state.selected, rt.state.bar_presses), (0, 1));
}

#[test]
fn navigation_semantics_expose_landmark_destination_and_current() {
    let rt = bar_runtime(0.0);
    let tree = rt.accessibility_json();
    let bar = a11y(&tree, "bar").unwrap();
    assert_eq!(bar["role"], "navigation");

    let home = a11y(&tree, "bar-home").unwrap();
    assert_eq!(home["role"], "button");
    assert_eq!(home["name"], "Home");
    assert_eq!(home["current"], "page");
    assert!(
        home["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "click"),
        "destination is actionable: {home}"
    );

    let notes = a11y(&tree, "bar-notes").unwrap();
    assert_eq!(notes["name"], "Notes");
    assert!(notes.get("current").is_none());

    let e = info(&rt, "bar-home");
    assert!(e.focusable);
    assert_eq!(e.label.as_deref(), Some("Home"));
}

fn panel_view(s: &State, _: &mut Cx<State>) -> El {
    let t = &s.theme;
    let home = NavigationDrawer::destination(t, "Home", &FOLDER, s.panel_selected == 0)
        .key("panel-home")
        .on_press(|s: &mut State| {
            s.panel_selected = 0;
            s.panel_presses += 1;
        });
    let notes = NavigationDrawer::destination(t, "Notes", &DRAFT, s.panel_selected == 1)
        .key("panel-notes")
        .on_press(|s: &mut State| {
            s.panel_selected = 1;
            s.panel_presses += 1;
        });
    let panel = NavigationPanel::new("Sections")
        .item(home, s.panel_selected == 0)
        .item(notes, s.panel_selected == 1)
        .build(t)
        .key("panel");
    row()
        .w(400.0)
        .h(300.0)
        .child(panel)
        .child(col().grow(1.0).min_w(0.0).child(text("Outlet")))
}

#[test]
fn panel_persists_drawer_destinations_with_selection_and_press() {
    let mut rt = Runtime::new(
        State::new(),
        panel_view,
        (400.0, 300.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    let ([x, y, w, h], _) = rt.presented("panel").unwrap();
    assert_eq!((x, y, w, h), (0.0, 0.0, 360.0, 300.0));
    assert_eq!(
        info(&rt, "panel-home").fill.hex(),
        rt.state.theme.color.secondary_container.hex()
    );
    assert_eq!(
        info(&rt, "panel-home").radius,
        rt.state.theme.shape.corner_full
    );
    assert_eq!(info(&rt, "panel-notes").fill.a, 0.0);

    let tree = rt.accessibility_json();
    let panel = a11y(&tree, "panel").unwrap();
    assert_eq!(panel["role"], "navigation");
    assert_eq!(panel["name"], "Sections");
    assert_eq!(a11y(&tree, "panel-home").unwrap()["current"], "page");
    assert!(a11y(&tree, "panel-notes").unwrap().get("current").is_none());

    let (nx, ny) = rt.find("panel-notes").unwrap();
    rt.pointer_down(nx, ny);
    rt.pointer_up(nx, ny);
    rt.frame(0.0);
    assert_eq!((rt.state.panel_selected, rt.state.panel_presses), (1, 1));
    rt.frame(1.0);

    let tree = rt.accessibility_json();
    assert_eq!(a11y(&tree, "panel-notes").unwrap()["current"], "page");
    assert!(a11y(&tree, "panel-home").unwrap().get("current").is_none());
    assert_eq!(
        info(&rt, "panel-notes").fill.hex(),
        rt.state.theme.color.secondary_container.hex()
    );
}
