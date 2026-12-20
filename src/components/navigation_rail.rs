//! A persistent, compact Material 3 navigation rail for wide layouts.
use crate::Theme;
use rune::{El, Icon, ScrollSpec, col};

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
        super::navigation_bar::NavigationBar::icon_destination(theme, name, symbol, selected, 56.0)
            .w_full()
            .min_h(56.0)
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
