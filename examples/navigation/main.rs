//! Navigation and shared-shell demo for rune-router and rune-material. Run it,
//! or render snapshots with
//! `cargo run -p rune-material-navigation -- --snap home.png --scene home`.

use rune::{AppSpec, Cx, El, Icon, Key, KeyEvent, PointerButton, ScrollSpec, Tx, col, row, text};
use rune_material::{
    Button, ButtonVariant, Card, CardVariant, DRAFT, FOLDER, FontScale, IconButton,
    IconButtonVariant, Ink, NavigationBar, NavigationDrawer, NavigationLayout, NavigationPanel,
    NavigationRail, PageTransition, Theme, TopAppBar, container_transform,
};
use rune_router::{
    DeepLink, Destination, NavigationDirection, Outcome, Page, PageId, PageMemory, Route,
    RouteState, Router, encode_segment,
};
use std::borrow::Cow;

#[cfg(test)]
mod tests;

static HOME: Icon = Icon {
    name: "navigation-home",
    view: 24.0,
    body: r#"<path fill="currentColor" d="M12 3 2 12h3v8h5v-6h4v6h5v-8h3L12 3z"/>"#,
};

static MENU: Icon = Icon {
    name: "navigation-menu",
    view: 24.0,
    body: r#"<path fill="currentColor" d="M3 6h18v2H3V6zm0 5h18v2H3v-2zm0 5h18v2H3v-2z"/>"#,
};

static BACK: Icon = Icon {
    name: "navigation-back",
    view: 24.0,
    body: r#"<path fill="currentColor" d="M20 11H7.83l5.59-5.59L12 4l-8 8 8 8 1.41-1.41L7.83 13H20v-2z"/>"#,
};

static FORWARD: Icon = Icon {
    name: "navigation-forward",
    view: 24.0,
    body: r#"<path fill="currentColor" d="M12 4l-1.41 1.41L16.17 11H4v2h12.17l-5.58 5.59L12 20l8-8z"/>"#,
};

struct Project {
    id: &'static str,
    name: &'static str,
    summary: &'static str,
    open_key: &'static str,
}

impl Destination for Project {
    fn location(&self) -> Cow<'_, str> {
        format!("/projects/{}", encode_segment(self.id)).into()
    }
}

const PROJECTS: &[Project] = &[
    Project {
        id: "orbit",
        name: "Orbit",
        summary: "A shared shell around a nested route, with Pop and history kept apart.",
        open_key: "open-orbit",
    },
    Project {
        id: "atlas",
        name: "Atlas",
        summary: "Selection follows the matched route, including child pages.",
        open_key: "open-atlas",
    },
    Project {
        id: "harbor",
        name: "Harbor",
        summary: "Back and Forward restore whole visits without disturbing the page stack.",
        open_key: "open-harbor",
    },
];

fn project(id: &str) -> Option<&'static Project> {
    PROJECTS.iter().find(|project| project.id == id)
}

#[derive(Clone, Copy)]
struct Policy;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Home,
    Projects,
    Notes,
}

struct State {
    theme: Theme,
    fonts: FontScale,
    ink: Ink,
    policy: Policy,
    router: Router<Policy, Page<State>, &'static str>,
    last_project: Option<&'static str>,
    links: DeepLink,
    drawer_open: bool,
    memory: PageMemory,
}

impl State {
    fn page_id(&self) -> PageId {
        self.router
            .page_id()
            .expect("only called for a matched page")
    }

    fn reverse(&self) -> bool {
        self.router.direction() == NavigationDirection::Reverse
    }
}

fn routes() -> Vec<Route<Policy, Page<State>>> {
    vec![
        Route::new("/", home),
        Route::<Policy, Page<State>>::new("/projects", projects)
            .child(Route::new(":id", project_page)),
        Route::new("/notes", notes),
    ]
}

fn init() -> State {
    let fonts = FontScale::from_desktop();
    let mut theme = Theme::light();
    fonts.apply(&mut theme);
    let policy = Policy;
    State {
        theme,
        fonts,
        ink: Ink::new(),
        policy,
        router: Router::new_with_results(routes(), "/", &policy).expect("valid navigation routes"),
        last_project: None,
        links: DeepLink::new(["rune-nav://app"]).expect("valid demo origin"),
        memory: PageMemory::new(),
        drawer_open: false,
    }
}

fn reset_scene(s: &mut State) {
    s.memory.clear();
    s.last_project = None;
    s.fonts = FontScale::default();
    s.theme = Theme::light();
    s.drawer_open = false;
}

fn scene_home(s: &mut State) {
    reset_scene(s);
    let _ = s.router.reset("/", &s.policy);
}

fn scene_projects(s: &mut State) {
    reset_scene(s);
    s.router.reset("/projects", &s.policy).unwrap();
}

fn scene_detail(s: &mut State) {
    reset_scene(s);
    let _ = s.router.reset("/projects", &s.policy);
    let _ = s.router.go("/projects/orbit", &s.policy);
}

fn scene_drawer(s: &mut State) {
    reset_scene(s);
    let _ = s.router.reset("/", &s.policy);
    s.drawer_open = true;
}

type Scene = (&'static str, fn(&mut State));
const SCENES: &[Scene] = &[
    ("home", scene_home),
    ("projects", scene_projects),
    ("detail", scene_detail),
    ("drawer", scene_drawer),
];

fn section_for(route: &RouteState) -> Section {
    let path = route.path();
    if path == "/projects" || path.starts_with("/projects/") {
        Section::Projects
    } else if path == "/notes" {
        Section::Notes
    } else {
        Section::Home
    }
}

fn title_for(route: &RouteState) -> String {
    match section_for(route) {
        Section::Home => "Home".into(),
        Section::Projects => route
            .param("id")
            .and_then(project)
            .map_or("Projects", |project| project.name)
            .into(),
        Section::Notes => "Notes".into(),
    }
}

fn heading(t: &Theme, title: &str) -> El {
    text(title)
        .font(t.type_scale.title_medium)
        .color(t.color.on_surface)
}

fn body(t: &Theme, line: impl rune::IntoTextStr) -> El {
    text(line)
        .font(t.type_scale.body_medium)
        .color(t.color.on_surface_variant)
        .wrap()
}

fn caption(t: &Theme, line: impl rune::IntoTextStr) -> El {
    text(line)
        .font(t.type_scale.label_medium)
        .color(t.color.on_surface_variant)
}

fn header(t: &Theme, eyebrow: &str, title: &str, description: &str) -> El {
    col()
        .w_full()
        .gap(6.0)
        .child(
            text(eyebrow)
                .font(t.type_scale.label_large)
                .color(t.color.primary),
        )
        .child(
            text(title)
                .font(t.type_scale.headline_medium)
                .color(t.color.on_surface)
                .wrap(),
        )
        .child(
            text(description)
                .font(t.type_scale.body_large)
                .color(t.color.on_surface_variant)
                .wrap(),
        )
}

fn info_card<I, L>(t: &Theme, key: &'static str, title: &str, lines: I) -> El
where
    I: IntoIterator<Item = L>,
    L: rune::IntoTextStr,
{
    let mut rows = col().w_full().gap(6.0);
    for line in lines {
        rows = rows.child(body(t, line));
    }
    Card::new()
        .variant(CardVariant::Outlined)
        .key(key)
        .width(260.0)
        .padding(16.0)
        .child(
            col()
                .w_full()
                .gap(10.0)
                .child(heading(t, title))
                .child(rows),
        )
        .build(t)
}

fn ready(available: bool) -> &'static str {
    if available { "available" } else { "empty" }
}

fn go(s: &mut State, location: impl Destination) {
    s.router
        .go(location, &s.policy)
        .expect("valid demo destination");
}

fn history_back(s: &mut State) -> bool {
    if s.drawer_open {
        s.drawer_open = false;
    } else {
        let _ = s.router.back(&s.policy);
    }
    true
}

fn history_forward(s: &mut State) -> bool {
    if !s.drawer_open {
        let _ = s.router.forward(&s.policy);
    }
    true
}

fn on_key(s: &mut State, event: &KeyEvent, _: &mut Tx) -> bool {
    if s.drawer_open {
        return match event.key {
            Key::Escape | Key::BrowserBack => history_back(s),
            Key::Left if event.mods.alt => history_back(s),
            Key::BrowserForward => true,
            Key::Right if event.mods.alt => true,
            _ => false,
        };
    }
    matches!(
        rune_router::handle_key(event, &mut s.router, &s.policy),
        Ok(Some(outcome)) if outcome != Outcome::Unavailable
    )
}

fn on_open_url(s: &mut State, url: &str, _: &mut Tx) {
    if let Ok(Outcome::Ready | Outcome::NotFound) = s.links.dispatch(url, &mut s.router, &s.policy)
    {
        s.drawer_open = false;
    }
}

fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let changed = s.ink.poll(now);
    s.fonts.poll(&mut s.theme, tx) || changed
}

fn destinations(
    t: &Theme,
    selected: Section,
    layout: NavigationLayout,
    prefix: &'static str,
) -> impl Iterator<Item = (El, bool)> {
    [
        (Section::Home, "Home", &HOME, "/", "home"),
        (
            Section::Projects,
            "Projects",
            &FOLDER,
            "/projects",
            "projects",
        ),
        (Section::Notes, "Notes", &DRAFT, "/notes", "notes"),
    ]
    .into_iter()
    .map(move |(section, name, icon, path, key)| {
        let active = section == selected;
        let item = match layout {
            NavigationLayout::Bar => NavigationBar::destination(t, name, icon, active),
            NavigationLayout::Rail => NavigationRail::destination(t, name, icon, active),
            NavigationLayout::Drawer => NavigationDrawer::destination(t, name, icon, active),
        };
        let item = item
            .key(format!("{prefix}-{key}"))
            .on_press(move |s: &mut State| {
                s.drawer_open = false;
                if s.router.location() != Some(path) {
                    go(s, path);
                }
            });
        (item, active)
    })
}

fn navigation(s: &State, selected: Section, layout: NavigationLayout, bottom: f32) -> El {
    let t = &s.theme;
    let (nav, key) = match layout {
        NavigationLayout::Bar => {
            let bar = destinations(t, selected, layout, "bar").fold(
                NavigationBar::new().bottom_inset(bottom),
                |bar, (item, _)| bar.item(item),
            );
            (bar.build(t), "bar")
        }
        NavigationLayout::Rail => {
            let rail = destinations(t, selected, layout, "rail")
                .fold(NavigationRail::new(), |rail, (item, _)| rail.item(item));
            (rail.build(t), "rail")
        }
        NavigationLayout::Drawer => {
            let panel = destinations(t, selected, layout, "panel").fold(
                NavigationPanel::new("Workspace"),
                |panel, (item, active)| panel.item(item, active),
            );
            (panel.build(t), "panel")
        }
    };
    nav.key(key).role("navigation").label("Primary")
}

fn drawer_overlay(s: &State, selected: Section, insets: [f32; 4]) -> El {
    let t = &s.theme;
    destinations(t, selected, NavigationLayout::Drawer, "drawer")
        .fold(
            NavigationDrawer::new("Navigation"),
            |drawer, (item, active)| drawer.item(item, active),
        )
        .insets(insets)
        .build(t, |s: &mut State| s.drawer_open = false)
        .key("drawer")
}

fn home(s: &State, route: &RouteState) -> El {
    let t = &s.theme;
    let history = [
        format!("Back {}", ready(s.router.can_go_back())),
        format!("Forward {}", ready(s.router.can_go_forward())),
        format!("Pop {}", ready(s.router.can_pop())),
    ];
    col()
        .key("home-page")
        .w_full()
        .gap(24.0)
        .child(header(
            t,
            "Workspace",
            "Home",
            "Resize the window to switch between the bottom bar, rail and drawer without leaving the current page.",
        ))
        .child(
            row()
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    Button::new("Open Orbit")
                        .icon(&FORWARD)
                        .key("home-open-orbit")
                        .ink(&s.ink)
                        .build(t)
                        .on_press(|s: &mut State| go(s, "/projects/orbit")),
                )
                .child(
                    Button::new("Browse projects")
                        .variant(ButtonVariant::Outlined)
                        .key("home-projects")
                        .ink(&s.ink)
                        .build(t)
                        .on_press(|s: &mut State| go(s, "/projects")),
                ),
        )
        .child(
            row()
                .gap(16.0)
                .flex_wrap()
                .items_start()
                .child(info_card(
                    t,
                    "home-location",
                    "Current route",
                    [route.location().to_owned()],
                ))
                .child(info_card(t, "home-history", "History", history))
                .child(info_card(
                    t,
                    "home-shortcuts",
                    "Shortcuts",
                    ["Alt+Left / Alt+Right", "Browser and mouse Back / Forward"],
                )),
        )
}

fn projects(s: &State, _: &RouteState) -> El {
    let t = &s.theme;
    let mut grid = row().gap(16.0).flex_wrap().items_start();
    for project in PROJECTS {
        let action = Button::new("Open")
            .variant(ButtonVariant::Tonal)
            .icon(&FORWARD)
            .key(project.open_key)
            .ink(&s.ink)
            .build(t)
            .on_press(move |s: &mut State| {
                s.router.push(project, &s.policy).expect("valid project");
            });
        let action = s
            .memory
            .focus::<State>(s.page_id(), project.open_key, action);
        let card = Card::new()
            .variant(CardVariant::Elevated)
            .key(project.id)
            .width(260.0)
            .padding(16.0)
            .child(
                col()
                    .w_full()
                    .gap(12.0)
                    .child(heading(t, project.name))
                    .child(body(t, project.summary))
                    .child(action),
            )
            .build(t);
        grid = grid.child(container_transform(card, project.id, t, s.reverse(), false));
    }
    col()
        .key("projects-page")
        .w_full()
        .gap(24.0)
        .child(header(
            t,
            "Library",
            "Projects",
            "Each project is a nested child route. Opening one builds the parent-to-leaf stack; Pop returns to this page.",
        ))
        .child(grid)
        .child(match s.last_project {
            Some(name) => caption(t, format!("Last viewed: {name}")).key("last-project"),
            None => caption(t, "Back and Forward restore earlier visits; Pop only unwinds the current page stack."),
        })
}

fn project_page(s: &State, route: &RouteState) -> El {
    let t = &s.theme;
    let id = route.param("id").unwrap_or("?");
    let record = project(id);
    let name = record.map_or("Unknown project", |project| project.name);
    let summary = record.map_or(
        "This nested project route resolves without a matching record.",
        |project| project.summary,
    );
    let history = [
        format!("Pop {}", ready(s.router.can_pop())),
        format!("Back {}", ready(s.router.can_go_back())),
        format!("Forward {}", ready(s.router.can_go_forward())),
    ];
    let page = col()
        .key("project-page")
        .fill(t.color.surface_container_low)
        .radius(t.shape.corner_large)
        .padding(20.0)
        .w_full()
        .gap(24.0)
        .child(header(t, "Projects", name, summary))
        .child(
            row().gap(8.0).center_y().flex_wrap().child(
                Button::new("Back to projects")
                    .variant(ButtonVariant::Outlined)
                    .icon(&BACK)
                    .key("pop-page")
                    .ink(&s.ink)
                    .build(t)
                    .on_press(move |s: &mut State| {
                        s.router.pop_with(name, &s.policy).expect("valid parent");
                        s.last_project = s.router.take_result();
                    }),
            ),
        )
        .child(
            row()
                .gap(16.0)
                .flex_wrap()
                .items_start()
                .child(info_card(
                    t,
                    "project-location",
                    "Current route",
                    [route.location().to_owned()],
                ))
                .child(info_card(t, "project-history", "Navigation", history)),
        );
    match record {
        Some(project) => container_transform(page, project.id, t, s.reverse(), false),
        None => page,
    }
}

fn notes(s: &State, _: &RouteState) -> El {
    let t = &s.theme;
    col()
        .key("notes-page")
        .w_full()
        .gap(24.0)
        .child(header(
            t,
            "Reference",
            "Notes",
            "Desktop conventions used by this navigation demo, all wired to real controls and the router.",
        ))
        .child(
            row()
                .gap(16.0)
                .flex_wrap()
                .items_start()
                .child(info_card(
                    t,
                    "notes-keyboard",
                    "Keyboard",
                    [
                        "Alt+Left / Alt+Right",
                        "BrowserBack / BrowserForward",
                        "Escape dismisses the drawer",
                    ],
                ))
                .child(info_card(
                    t,
                    "notes-pointer",
                    "Pointer",
                    [
                        "Mouse Back / Forward buttons",
                        "Outside press or swipe closes the drawer",
                        "Back closes an overlay before history",
                    ],
                )),
        )
        .child(caption(
            t,
            "The drawer is modal: background controls do not receive input while it is open.",
        ))
}

fn shell(s: &State, route: &RouteState, child: El, cx: &Cx<State>) -> El {
    let insets @ [top, right, bottom, left] = cx.safe_area();
    let layout = NavigationLayout::for_width(cx.window_size().0 - left - right);
    let compact = layout == NavigationLayout::Bar;
    let t = &s.theme;
    let c = &t.color;
    let selected = section_for(route);

    let mut bar = TopAppBar::new(title_for(route));
    if compact {
        bar = bar.navigation(
            IconButton::new(&MENU, "Open navigation")
                .variant(IconButtonVariant::Standard)
                .key("open-drawer")
                .ink(&s.ink)
                .build(t)
                .help("Navigation")
                .on_press(|s: &mut State| s.drawer_open = true),
        );
    }

    let back = IconButton::new(&BACK, "Back")
        .variant(IconButtonVariant::Standard)
        .key("history-back")
        .disabled(!s.router.can_go_back())
        .ink(&s.ink)
        .build(t)
        .help("Back · Alt+Left")
        .on_press(|s: &mut State| {
            let _ = s.router.back(&s.policy);
        });
    let forward = IconButton::new(&FORWARD, "Forward")
        .variant(IconButtonVariant::Standard)
        .key("history-forward")
        .disabled(!s.router.can_go_forward())
        .ink(&s.ink)
        .build(t)
        .help("Forward · Alt+Right")
        .on_press(|s: &mut State| {
            let _ = s.router.forward(&s.policy);
        });
    let bar = bar.action(back).action(forward).build(t).key("top-app-bar");

    let page_id = s.page_id();
    let outlet_key = format!("outlet-{page_id}");
    let viewport = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(col().w_full().padding(24.0).gap(24.0).child(child));
    let outlet = s.memory.scroll::<State>(page_id, &outlet_key, viewport);
    let motion = match (s.router.direction(), selected) {
        (NavigationDirection::Replace, _) => PageTransition::Fade,
        (_, Section::Home) => PageTransition::FadeThrough,
        (_, Section::Notes) => PageTransition::SharedAxisY,
        (_, Section::Projects) if route.param("id").is_some() => PageTransition::SharedAxisZ,
        (_, Section::Projects) => PageTransition::SharedAxisX,
    };
    let outlet = motion.apply(outlet, t, s.reverse(), cx.is_reduced_motion());
    let (exit, exit_motion) = motion.exit(t, s.reverse(), cx.is_reduced_motion());
    let nav = navigation(s, selected, layout, bottom);
    let content = col()
        .key("content")
        .child_exit(exit)
        .child_exit_motion(exit_motion)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(c.surface)
        .child(bar)
        .child(outlet);

    let body = row().key("body").w_full().grow(1.0).min_h(0.0);
    let frame = col().w_full().h_full().pt(top).pl(left).pr(right);
    let frame = if compact {
        frame.child(body.child(content)).child(nav)
    } else {
        frame.pb(bottom).child(body.child(nav).child(content))
    };
    let mut root = col()
        .key("shell")
        .w_full()
        .h_full()
        .fill(c.surface)
        .child(frame)
        .on_button(|s: &mut State, button, _| match button {
            PointerButton::Back => history_back(s),
            PointerButton::Forward => history_forward(s),
            _ => false,
        });
    if s.drawer_open {
        root = root.child(drawer_overlay(s, selected, insets));
    }
    root
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    s.router
        .build_in(s, &s.policy, |s, route, child| shell(s, route, child, cx))
}

fn main() {
    rune::url_schemes(["rune-nav"]);
    rune::App::new(AppSpec::<State> {
        scenes: SCENES,
        setup: Some(|s, waker| s.fonts.watch(waker)),
        on_key: Some(on_key),
        poll: Some(poll),
        ..AppSpec::new("Rune Material Navigation", (960.0, 680.0), init, view)
    })
    .on_open_url(on_open_url)
    .run();
}
