//! Finger-tracking pages for a small, fixed set of destinations.
use rune::{El, ScrollSnapAlign, ScrollSnapStop, ScrollSnapType, Tx, col, row};

/// Pages stay mounted, so each can own an independent vertical scroll view.
/// Use the same key and viewport width for the pager and its navigation controls.
#[derive(Clone, Copy)]
pub struct HorizontalPager {
    key: &'static str,
    width: f32,
}

impl HorizontalPager {
    pub fn new(key: &'static str, width: f32) -> Self {
        Self { key, width }
    }

    /// Navigate from a tab button. Rune handles interruptions and reduced motion.
    pub fn go_to(self, tx: &mut Tx, index: usize) {
        tx.scroll_to(self.key, self.width * index as f32, 0.);
    }

    /// `initial` applies only at mount. Commit navigation from `settled`, not
    /// from intermediate offsets: a drag may reverse or return to its start.
    pub fn build<S: 'static>(
        self,
        initial: usize,
        pages: impl IntoIterator<Item = (&'static str, El)>,
        settled: impl Fn(&mut S, &str) + 'static,
    ) -> El {
        let mut strip = row().h_full();
        for (key, page) in pages {
            strip = strip.child(
                col()
                    .key(key)
                    .w(self.width)
                    .h_full()
                    .shrink_by(0.)
                    .scroll_snap_align(ScrollSnapAlign::Start)
                    .scroll_snap_stop(ScrollSnapStop::Always)
                    .child(page),
            );
        }
        col()
            .key(self.key)
            .w(self.width)
            .scroll_x()
            .scroll_snap_type(ScrollSnapType::x_mandatory())
            .on_mount_any(move |tx| tx.scroll_to_x(self.key, self.width * initial as f32))
            .on_scroll_snap(move |s: &mut S, key| {
                if let Some(key) = key {
                    settled(s, key);
                }
            })
            .child(strip)
    }
}
