//! Grouped settings rows. The caller supplies localized labels and owns the state.
use crate::{Divider, Theme};
use rune::{El, col, row, text};

pub struct SettingsSection {
    title: String,
    rows: Vec<El>,
}

impl SettingsSection {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            rows: Vec::new(),
        }
    }

    pub fn tile(mut self, row: El) -> Self {
        self.rows.push(row);
        self
    }

    pub fn build(self, theme: &Theme) -> El {
        let mut group = col()
            .w_full()
            .fill(theme.color.surface_container_low)
            .radius(theme.shape.corner_large);
        for (i, row) in self.rows.into_iter().enumerate() {
            if i > 0 {
                group = group.child(col().px(16.0).child(Divider::new().build(theme)));
            }
            group = group.child(row);
        }
        col()
            .w_full()
            .gap(6.0)
            .child(
                text(self.title)
                    .px(12.0)
                    .font(theme.type_scale.title_small)
                    .color(theme.color.primary)
                    .wrap(),
            )
            .child(group)
    }
}

pub struct SettingsTile {
    title: String,
    detail: Option<String>,
    trailing: Option<El>,
}

impl SettingsTile {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            detail: None,
            trailing: None,
        }
    }

    pub fn detail(mut self, value: impl Into<String>) -> Self {
        self.detail = Some(value.into());
        self
    }

    pub fn trailing(mut self, value: El) -> Self {
        self.trailing = Some(value);
        self
    }

    pub fn build(self, theme: &Theme) -> El {
        let mut words = col().w(0.0).grow(1.0).min_w(0.0).gap(2.0).child(
            text(&self.title)
                .font(theme.type_scale.body_large)
                .color(theme.color.on_surface)
                .wrap(),
        );
        let mut accessible = self.title;
        if let Some(detail) = self.detail {
            accessible.push_str(": ");
            accessible.push_str(&detail);
            words = words.child(
                text(detail)
                    .font(theme.type_scale.body_small)
                    .color(theme.color.on_surface_variant)
                    .wrap(),
            );
        }
        let mut tile = row()
            .w_full()
            .min_h(56.0)
            .px(16.0)
            .py(8.0)
            .gap(12.0)
            .center_y()
            .role("button")
            .label(accessible)
            .focusable(true)
            .radius(theme.shape.corner_medium)
            .hover(theme.color.on_surface.alpha(theme.state.hover))
            .press(theme.color.on_surface.alpha(theme.state.pressed))
            .child(words.a11y_hidden());
        if let Some(trailing) = self.trailing {
            tile = tile.child(trailing.a11y_hidden());
        }
        tile
    }
}
