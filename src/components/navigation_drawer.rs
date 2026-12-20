//! Modal navigation drawer. Mount the built overlay as the last child of the
//! window while open. The host owns navigation, selection and visibility.
use crate::{Scrim, Theme};
use rune::{El, Icon, Phase, ScrollSpec, SwipeEdge, Transition, col, el, icon, row, text};

const OPEN: rune::Spring = rune::Spring::new(0.22, 0.0);
const CLOSE: rune::Curve = rune::Curve::tween(0.26, rune::Easing::EASE_IN_OUT);

#[derive(Default)]
pub struct DrawerDrag {
    offset: f32,
    start: Option<std::time::Instant>,
    opening: bool,
}

impl DrawerDrag {
    pub fn opening(&self) -> bool {
        self.opening
    }

    /// Keep the edge recognizer mounted until release. Installing a focus modal
    /// during the drag would cancel the pointer stream in Rune.
    pub fn open_from_edge(&mut self, d: &rune::Drag, tx: &mut rune::Tx, width: f32) -> bool {
        let width = (width - 56.0).clamp(1.0, 360.0);
        if d.phase == Phase::Up {
            let fast = self.start.take().is_some_and(|start| {
                d.dx > 24.0 && d.dx / start.elapsed().as_secs_f32().max(0.001) > 550.0
            });
            self.opening = false;
            self.offset = 0.0;
            return !d.cancelled() && (fast || d.dx >= width * 0.35);
        }
        self.start.get_or_insert_with(std::time::Instant::now);
        self.opening = true;
        self.offset = (d.dx - width).clamp(-width, 0.0);
        tx.instant();
        true
    }
    pub fn offset(&self) -> f32 {
        self.offset
    }
}

#[derive(Clone)]
pub struct NavigationDrawer {
    title: String,
    items: Vec<(El, bool)>,
    footer: Option<El>,
    insets: [f32; 4],
    stretch: Option<(crate::edge_stretch::EdgeStretch, bool)>,
}

pub(super) fn drawer_items(theme: &Theme, destinations: Vec<(El, bool)>) -> El {
    let mut items = col().w_full();
    for (mut item, selected) in destinations {
        if selected {
            item = item
                .fill(theme.color.secondary_container)
                .radius(theme.shape.corner_full)
                .current(rune::Current::Page);
        }
        items = items.child(item);
    }
    items
}

impl NavigationDrawer {
    /// Attach to the page root while the modal is closed. Android system Back
    /// keeps priority where the OS reserves the edge.
    pub fn edge_opener<S: 'static>(page: El, open: impl Fn(&mut S) + 'static) -> El {
        page.on_edge_drag(SwipeEdge::Left, 24.0, move |s, d, _| {
            if d.phase == Phase::Up && !d.cancelled() && d.dx > 48.0 {
                open(s);
            }
        })
    }

    /// A single-line M3 destination; attach the app's navigation handler to the result.
    pub fn destination(theme: &Theme, name: &str, leading: &'static Icon, selected: bool) -> El {
        let c = &theme.color;
        let fg = if selected {
            c.on_secondary_container
        } else {
            c.on_surface_variant
        };
        row()
            .role("button")
            .label(name)
            .focusable(true)
            .w_full()
            .h(56.0)
            .px(16.0)
            .gap(12.0)
            .center_y()
            .radius(theme.shape.corner_full)
            .hover(fg.alpha(theme.state.hover))
            .press(fg.alpha(theme.state.pressed))
            .child(icon(leading, 24.0).color(fg))
            .child(
                text(name)
                    .font(theme.type_scale.label_large)
                    .color(fg)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
    }
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            items: Vec::new(),
            footer: None,
            insets: [0.0; 4],
            stretch: None,
        }
    }

    /// Append a caller-built destination, highlighting it when selected.
    pub fn item(mut self, destination: El, selected: bool) -> Self {
        self.items.push((destination, selected));
        self
    }

    /// Pin an optional control below the scrollable destinations.
    pub fn footer(mut self, control: El) -> Self {
        self.footer = Some(control);
        self
    }

    /// Panel insets in Rune safe-area order: top, right, bottom, left.
    pub fn insets(mut self, insets: [f32; 4]) -> Self {
        self.insets = insets;
        self
    }

    /// Stretch the scrolling items, leaving the header and footer fixed.
    /// Register the handle with the application's edge-stretch compositor.
    pub fn edge_stretch(
        mut self,
        handle: &crate::edge_stretch::EdgeStretch,
        enabled: bool,
    ) -> Self {
        self.stretch = Some((handle.clone(), enabled));
        self
    }

    /// Swipe left on the sheet, press Escape/Back, or tap outside to dismiss.
    pub fn build<S: 'static>(
        self,
        theme: &Theme,
        dismiss: impl Fn(&mut S) + Clone + 'static,
    ) -> El {
        self.build_into(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
            theme,
            dismiss,
        )
    }

    /// Append the scrim and sheet to a persistent page root, so Rune can
    /// animate each layer out independently when the drawer closes.
    pub fn build_into<S: 'static>(
        self,
        root: El,
        theme: &Theme,
        dismiss: impl Fn(&mut S) + Clone + 'static,
    ) -> El {
        let swipe = dismiss.clone();
        self.layers(root, theme, dismiss, (0.0, false), move |s, d, _| {
            if d.phase == Phase::Up && !d.cancelled() && -d.dx > 48.0 && -d.dx > d.dy.abs() {
                swipe(s);
            }
        })
    }

    pub fn build_into_tracking<S: 'static>(
        self,
        root: El,
        theme: &Theme,
        dismiss: impl Fn(&mut S) + Clone + 'static,
        position: &DrawerDrag,
        drag: impl Fn(&mut S) -> &mut DrawerDrag + 'static,
    ) -> El {
        let swipe = dismiss.clone();
        self.layers(
            root,
            theme,
            dismiss,
            (position.offset, position.opening),
            move |s, d, tx| {
                let state = drag(s);
                if d.phase == Phase::Down {
                    state.start = Some(std::time::Instant::now());
                } else if d.phase == Phase::Up {
                    let elapsed = state
                        .start
                        .take()
                        .map_or(1.0, |t| t.elapsed().as_secs_f32().max(0.001));
                    let distance = -d.dx;
                    let close = !d.cancelled()
                        && distance > d.dy.abs()
                        && (distance > d.w * 0.35
                            || (distance > 24.0 && distance / elapsed > 550.0));
                    state.offset = 0.0;
                    if close {
                        swipe(s);
                    }
                } else if -d.dx > d.dy.abs() || state.offset < 0.0 {
                    state.offset = d.dx.clamp(-d.w, 0.0);
                    tx.instant();
                } else {
                    tx.live_only();
                }
            },
        )
    }

    fn layers<S: 'static>(
        self,
        root: El,
        theme: &Theme,
        dismiss: impl Fn(&mut S) + Clone + 'static,
        position: (f32, bool),
        drag: impl Fn(&mut S, &mut rune::Drag, &mut rune::Tx) + 'static,
    ) -> El {
        let [top, right, bottom, left] = self.insets;
        let scroll = col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec {
            stick_bottom: false,
        });
        let items = drawer_items(theme, self.items);
        let items = match self.stretch {
            Some((handle, enabled)) => handle.viewport(scroll, items, enabled),
            None => scroll.child(items),
        };
        let header = row().h(56.0).px(16.0).center_y().child(
            text(self.title)
                .font(theme.type_scale.title_small)
                .color(theme.color.on_surface_variant),
        );
        let mut panel = col()
            .w_full()
            .max_w(360.0)
            .h_full()
            .pl(12.0 + left)
            .pr(12.0)
            .pt(top + 12.0)
            .pb(bottom + 12.0)
            .corners(theme.shape.corner_large_end())
            .fill(theme.color.surface_container_low)
            .offset(position.0, 0.0)
            .offset_motion(OPEN)
            .on_drag(drag)
            .child(header)
            .child(items);
        if let Some(footer) = self.footer {
            panel = panel.child(footer);
        }
        let panel = crate::components::elevation(panel, theme, 1).key("sheet");
        root.child(
            Scrim::new()
                .build(theme)
                .key("scrim")
                .transition(Transition::opacity())
                .transition_motion(OPEN, CLOSE)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
        )
        .child(
            col()
                .key("drawer-slide")
                .transition(Transition::move_edge(rune::Edge::Leading))
                .transition_motion(OPEN, CLOSE)
                .pin(Some(0.0), Some(0.0), Some(right + 56.0), Some(0.0))
                .child(if position.1 {
                    panel
                } else {
                    // Rune confines pointer buttons to the modal subtree.
                    let back = dismiss.clone();
                    panel
                        .on_button(move |s: &mut S, button, _| {
                            if button != rune::PointerButton::Back {
                                return false;
                            }
                            back(s);
                            true
                        })
                        .modal(true, dismiss)
                }),
        )
    }
}
