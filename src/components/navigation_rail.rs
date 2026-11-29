//! A persistent, compact Material 3 navigation rail for wide layouts.
use crate::Theme;
use rune::{El, Icon, ScrollSpec, col, icon, row, text};

#[derive(Clone, Default)]
pub struct NavigationRail {
    destinations: Vec<El>,
    header: Option<El>,
}

impl NavigationRail {
    pub fn new() -> Self {
        Self::default()
    }

    /// Optional leading action, kept visible when the destinations scroll.
    pub fn header(mut self, control: El) -> Self {
        self.header = Some(control);
        self
    }

    pub fn item(mut self, control: El) -> Self {
        self.destinations.push(control);
        self
    }

    pub fn destination(theme: &Theme, name: &str, symbol: &'static Icon, selected: bool) -> El {
        let c = &theme.color;
        let mut indicator = row()
            .w(56.0)
            .h(32.0)
            .center()
            .radius(theme.shape.corner_full);
        if selected {
            indicator = indicator.fill(c.secondary_container);
        }
        col()
            .role("button")
            .focusable(true)
            .label(name)
            .w_full()
            .min_h(56.0)
            .center()
            .gap(4.0)
            .radius(theme.shape.corner_medium)
            .hover(c.on_surface.alpha(theme.state.hover))
            .press(c.on_surface.alpha(theme.state.pressed))
            .child(indicator.child(icon(symbol, 24.0).color(if selected {
                c.on_secondary_container
            } else {
                c.on_surface_variant
            })))
            .child(
                text(name)
                    .font(theme.type_scale.label_medium)
                    .color(if selected {
                        c.on_surface
                    } else {
                        c.on_surface_variant
                    })
                    .max_w(76.0)
                    .truncate(),
            )
    }

    pub fn build(self, theme: &Theme) -> El {
        let mut rail = col()
            .w(80.0)
            .min_w(80.0)
            .h_full()
            .py(12.0)
            .gap(12.0)
            .center_y()
            .fill(theme.color.surface_container);
        if let Some(header) = self.header {
            rail = rail.child(header);
        }
        let mut items = col()
            .w_full()
            .min_h(0.0)
            .grow(1.0)
            .gap(4.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            });
        for item in self.destinations {
            items = items.child(item);
        }
        rail.child(items)
    }
}
