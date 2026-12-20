//! Material 3 bottom navigation bar, adaptive breakpoints and a persistent
//! navigation panel for wide layouts. The application owns navigation,
//! selection and press handlers.

use crate::Theme;
use rune::{Current, El, Icon, ScrollSpec, col, icon, row, text};

const BAR_HEIGHT: f32 = 80.0;
const DESTINATION_MIN_HEIGHT: f32 = 64.0;
const PANEL_WIDTH: f32 = 360.0;

/// Which navigation container suits the available width.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavigationLayout {
    Bar,
    Rail,
    Drawer,
}

impl NavigationLayout {
    /// Below 600 pt a bottom bar, 600 to 1199 pt a rail, and 1200 pt and up a
    /// persistent navigation drawer.
    pub fn for_width(width: f32) -> Self {
        if width >= 1200.0 {
            Self::Drawer
        } else if width >= 600.0 {
            Self::Rail
        } else {
            Self::Bar
        }
    }
}

/// Builder for a bottom navigation bar. Destinations are usually built with
/// [`NavigationBar::destination`]; attach the app's press handler to each item.
#[derive(Clone, Default)]
pub struct NavigationBar {
    items: Vec<El>,
    bottom_inset: f32,
}

impl NavigationBar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn item(mut self, destination: El) -> Self {
        self.items.push(destination);
        self
    }

    /// Reserve a bottom safe-area inset inside the bar's painted surface so
    /// destinations sit above the system navigation area.
    pub fn bottom_inset(mut self, inset: f32) -> Self {
        self.bottom_inset = if inset.is_finite() {
            inset.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// A bottom-bar destination with a 64 by 32 pt active indicator. Selection
    /// marks the item as the current page for accessibility.
    pub fn destination(theme: &Theme, name: &str, symbol: &'static Icon, selected: bool) -> El {
        Self::icon_destination(theme, name, symbol, selected, 64.0)
            .w(0.0)
            .grow(1.0)
            .min_w(0.0)
            .min_h(DESTINATION_MIN_HEIGHT)
    }

    pub(super) fn icon_destination(
        theme: &Theme,
        name: &str,
        symbol: &'static Icon,
        selected: bool,
        indicator_width: f32,
    ) -> El {
        let c = &theme.color;
        let fg = if selected {
            c.on_secondary_container
        } else {
            c.on_surface_variant
        };
        let mut indicator = row()
            .w(indicator_width)
            .h(32.0)
            .center()
            .radius(theme.shape.corner_full);
        if selected {
            indicator = indicator.fill(c.secondary_container);
        }
        let mut destination = col()
            .role("button")
            .label(name)
            .focusable(true)
            .center()
            .gap(4.0)
            .radius(theme.shape.corner_medium)
            .hover(c.on_surface.alpha(theme.state.hover))
            .press(c.on_surface.alpha(theme.state.pressed))
            .child(indicator.child(icon(symbol, 24.0).color(fg)))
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
            );
        if selected {
            destination = destination.current(Current::Page);
        }
        destination
    }

    pub fn build(self, theme: &Theme) -> El {
        let mut items = row().w_full().h(BAR_HEIGHT).center_y();
        for item in self.items {
            items = items.child(item);
        }
        col()
            .role("navigation")
            .w_full()
            .fill(theme.color.surface_container)
            .pb(self.bottom_inset)
            .child(items)
    }
}

/// Builder for a persistent navigation drawer for wide layouts. It consumes
/// destinations built with [`crate::NavigationDrawer::destination`] and marks
/// the selected item as the current page.
#[derive(Clone)]
pub struct NavigationPanel {
    title: String,
    items: Vec<(El, bool)>,
}

impl NavigationPanel {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            items: Vec::new(),
        }
    }

    /// Append a caller-built destination, highlighting it when selected.
    pub fn item(mut self, destination: El, selected: bool) -> Self {
        self.items.push((destination, selected));
        self
    }

    pub fn build(self, theme: &Theme) -> El {
        let title = self.title;
        let items = super::navigation_drawer::drawer_items(theme, self.items);
        let list = col()
            .w_full()
            .min_h(0.0)
            .grow(1.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(items);
        col()
            .role("navigation")
            .label(title.clone())
            .w(PANEL_WIDTH)
            .h_full()
            .pl(12.0)
            .pr(12.0)
            .pt(12.0)
            .pb(12.0)
            .fill(theme.color.surface_container_low)
            .child(
                row().h(56.0).px(16.0).center_y().child(
                    text(title)
                        .font(theme.type_scale.title_small)
                        .color(theme.color.on_surface_variant)
                        .truncate(),
                ),
            )
            .child(list)
    }
}

#[cfg(test)]
#[path = "navigation_bar_tests.rs"]
mod tests;
