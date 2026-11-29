//! Modal navigation drawer. Mount the built overlay as the last child of the
//! window while open. The host owns navigation, selection and visibility.
use crate::{Scrim, Theme};
use rune::{El, Icon, Phase, ScrollSpec, SwipeEdge, Transition, col, el, icon, row, text};

#[derive(Clone)]
pub struct NavigationDrawer {
    title: String,
    items: Vec<(El, bool)>,
    footer: Option<El>,
    insets: [f32; 4],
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

    /// Swipe left on the sheet, press Escape/Back, or tap outside to dismiss.
    pub fn build<S: 'static>(
        self,
        theme: &Theme,
        dismiss: impl Fn(&mut S) + Clone + 'static,
    ) -> El {
        let [top, right, bottom, left] = self.insets;
        let mut items = col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec {
            stick_bottom: false,
        });
        for (mut item, selected) in self.items {
            if selected {
                item = item
                    .fill(theme.color.secondary_container)
                    .radius(theme.shape.corner_full);
            }
            items = items.child(item);
        }
        let header = row().h(56.0).px(16.0).center_y().child(
            text(self.title)
                .font(theme.type_scale.title_small)
                .color(theme.color.on_surface_variant),
        );
        let swipe = dismiss.clone();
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
            .on_drag(move |s, d, _| {
                if d.phase == Phase::Up && !d.cancelled() && -d.dx > 48.0 && -d.dx > d.dy.abs() {
                    swipe(s);
                }
            })
            .child(header)
            .child(items);
        if let Some(footer) = self.footer {
            panel = panel.child(footer);
        }
        let panel = crate::components::elevation(panel, theme, 1)
            .key("sheet")
            .transition(Transition::move_edge(rune::Edge::Leading));
        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .child(
                Scrim::new()
                    .build(theme)
                    .key("scrim")
                    .transition(Transition::opacity())
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
            )
            .child(
                col()
                    .pin(Some(0.0), Some(0.0), Some(right + 56.0), Some(0.0))
                    .child(panel.modal(true, dismiss)),
            )
    }
}
