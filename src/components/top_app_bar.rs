//! A small Material 3 top app bar. The host handles system-bar insets.
use crate::Theme;
use rune::{El, row, text};

/// A start-aligned title with optional leading navigation and trailing actions.
#[derive(Clone)]
pub struct TopAppBar {
    title: String,
    navigation: Option<El>,
    actions: Vec<El>,
}

impl TopAppBar {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            navigation: None,
            actions: Vec::new(),
        }
    }

    pub fn navigation(mut self, control: El) -> Self {
        self.navigation = Some(control);
        self
    }

    pub fn action(mut self, control: El) -> Self {
        self.actions.push(control);
        self
    }

    pub fn build(self, theme: &Theme) -> El {
        let mut bar = row()
            .w_full()
            .min_h(64.0)
            .center_y()
            .gap(8.0)
            .pl(if self.navigation.is_some() { 4.0 } else { 16.0 })
            .pr(4.0)
            .fill(theme.color.surface);
        if let Some(control) = self.navigation {
            bar = bar.child(control);
        }
        bar = bar.child(
            text(self.title)
                .font(theme.type_scale.title_large)
                .color(theme.color.on_surface)
                .w(0.0)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
        for action in self.actions {
            bar = bar.child(action);
        }
        bar
    }
}
