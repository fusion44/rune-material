//! A small Material 3 top app bar. The host handles system-bar insets.
use crate::Theme;
use rune::{El, row, text};

/// A start-aligned title with optional leading navigation and trailing actions.
#[derive(Clone)]
pub struct TopAppBar {
    title: String,
    title_control: Option<El>,
    navigation: Option<El>,
    actions: Vec<El>,
}

impl TopAppBar {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            title_control: None,
            navigation: None,
            actions: Vec::new(),
        }
    }

    pub fn navigation(mut self, control: El) -> Self {
        self.navigation = Some(control);
        self
    }

    /// Replace the static title with an interactive title (such as a tab picker).
    pub fn title_control(mut self, control: El) -> Self {
        self.title_control = Some(control);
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
            self.title_control
                .unwrap_or_else(|| {
                    text(self.title)
                        .font(theme.type_scale.title_large)
                        .color(theme.color.on_surface)
                        .truncate()
                })
                .w(0.0)
                .grow(1.0)
                .min_w(0.0),
        );
        for action in self.actions {
            bar = bar.child(action);
        }
        bar
    }
}
