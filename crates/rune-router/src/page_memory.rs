//! Per-page scroll offsets and focus memory for Rune views.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use rune::{El, ScrollPos, ScrollSource};

use crate::PageId;

/// Most pages whose scroll and focus state are retained.
const MAX_PAGES: usize = 32;
/// Most scroll viewports remembered for one page.
const MAX_SCROLL_KEYS: usize = 32;

/// Remembers scroll offsets and the last focused control per committed page.
///
/// Attach scroll and focus state to Rune elements with [`Self::scroll`] and
/// [`Self::focus`]. Both are restored when the element mounts again, so a page
/// that is revisited through Back/Forward or a new visit gets its own state.
/// Cloning shares the same memory, and [`Self::clear`] discards every page.
#[derive(Clone, Debug, Default)]
pub struct PageMemory {
    inner: Rc<RefCell<Memory>>,
}

#[derive(Debug, Default)]
struct Memory {
    pages: HashMap<PageId, PageEntry>,
    order: VecDeque<PageId>,
}

#[derive(Debug, Default)]
struct PageEntry {
    scroll: HashMap<String, [f32; 2]>,
    scroll_order: VecDeque<String>,
    focus: Option<RememberedFocus>,
}

#[derive(Debug)]
struct RememberedFocus {
    key: String,
    ring: bool,
}

impl PageMemory {
    /// Creates an empty page memory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Discards every remembered page, scroll offset and focused control.
    pub fn clear(&self) {
        self.inner.borrow_mut().clear();
    }

    /// Assigns `key` to a scrollable element and remembers its offset for `page`.
    ///
    /// The element must already be a Rune scroll viewport (`scroll`,
    /// `scroll_x` or `scroll_xy`). On remount, a remembered offset is requested
    /// before the first frame draws. Resizing or rebuilding the view does not
    /// remount the element and therefore does not move it.
    pub fn scroll<S: 'static>(&self, page: PageId, key: &str, el: El) -> El {
        let scroll_memory = Rc::clone(&self.inner);
        let scroll_key = key.to_owned();
        let mount_memory = Rc::clone(&self.inner);
        let mount_key = key.to_owned();
        el.key(key)
            .chain_scroll_offset(move |pos: ScrollPos| {
                if pos.source == ScrollSource::None {
                    return;
                }
                scroll_memory
                    .borrow_mut()
                    .remember_scroll(page, &scroll_key, pos.offset);
            })
            .on_mount::<S>(move |_, tx| {
                let offset = mount_memory.borrow_mut().saved_scroll(page, &mount_key);
                if let Some(offset) = offset
                    && offset != [0.0, 0.0]
                {
                    tx.scroll_to_instant(mount_key.clone(), offset[0], offset[1]);
                }
            })
    }

    /// Assigns `key` to a focusable control and remembers its focus for `page`.
    ///
    /// Losing focus (including unmounting the page) is not remembered; the
    /// most recent control that gained focus stays the page's remembered
    /// control. On remount, only a control whose own key matches that
    /// remembered control requests focus. Rebuilds and resizes do not remount
    /// the control and therefore do not move focus.
    pub fn focus<S: 'static>(&self, page: PageId, key: &str, el: El) -> El {
        let focus_memory = Rc::clone(&self.inner);
        let focus_key = key.to_owned();
        let mount_memory = Rc::clone(&self.inner);
        let mount_key = key.to_owned();
        el.key(key)
            .chain_on_focus_change::<S>(move |_, focused, tx| {
                if focused {
                    focus_memory
                        .borrow_mut()
                        .remember_focus(page, &focus_key, tx.focus_visible());
                }
            })
            .on_mount::<S>(move |_, tx| {
                let ring = mount_memory.borrow_mut().saved_focus(page, &mount_key);
                if let Some(ring) = ring {
                    tx.focus(mount_key.clone(), ring);
                }
            })
    }
}

impl Memory {
    fn clear(&mut self) {
        self.pages.clear();
        self.order.clear();
    }

    fn page_mut(&mut self, page: PageId) -> &mut PageEntry {
        if let Some(index) = self.order.iter().position(|&entry| entry == page) {
            if index + 1 != self.order.len() {
                self.order.remove(index);
                self.order.push_back(page);
            }
            return self.pages.get_mut(&page).expect("ordered page is retained");
        }
        if self.pages.len() == MAX_PAGES
            && let Some(oldest) = self.order.pop_front()
        {
            self.pages.remove(&oldest);
        }
        self.order.push_back(page);
        self.pages.entry(page).or_default()
    }

    fn touch(&mut self, page: PageId) {
        if self.order.back() == Some(&page) {
            return;
        }
        if let Some(index) = self.order.iter().position(|&entry| entry == page) {
            self.order.remove(index);
            self.order.push_back(page);
        }
    }

    fn remember_scroll(&mut self, page: PageId, key: &str, offset: [f32; 2]) {
        self.page_mut(page).remember_scroll(key, offset);
    }

    fn saved_scroll(&mut self, page: PageId, key: &str) -> Option<[f32; 2]> {
        let offset = self.pages.get(&page)?.scroll.get(key).copied()?;
        self.touch(page);
        Some(offset)
    }

    fn remember_focus(&mut self, page: PageId, key: &str, ring: bool) {
        self.page_mut(page).remember_focus(key, ring);
    }

    fn saved_focus(&mut self, page: PageId, key: &str) -> Option<bool> {
        let focus = self.pages.get(&page)?.focus.as_ref()?;
        if focus.key != key {
            return None;
        }
        let ring = focus.ring;
        self.touch(page);
        Some(ring)
    }
}

impl PageEntry {
    fn remember_scroll(&mut self, key: &str, offset: [f32; 2]) {
        if let Some(saved) = self.scroll.get_mut(key) {
            *saved = offset;
            return;
        }
        if self.scroll.len() == MAX_SCROLL_KEYS
            && let Some(oldest) = self.scroll_order.pop_front()
        {
            self.scroll.remove(&oldest);
        }
        self.scroll_order.push_back(key.to_owned());
        self.scroll.insert(key.to_owned(), offset);
    }

    fn remember_focus(&mut self, key: &str, ring: bool) {
        if let Some(focus) = self.focus.as_mut()
            && focus.key == key
        {
            focus.ring = ring;
            return;
        }
        self.focus = Some(RememberedFocus {
            key: key.to_owned(),
            ring,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use rune::{Cx, El, Env, Runtime, ScrollPos, ScrollSpec, col, el};

    use super::*;
    use crate::{PageId, Route, Router};

    struct App {
        router: Router<(), &'static str>,
        memory: PageMemory,
        seen_scroll: Rc<Cell<f32>>,
        b_focus_key: &'static str,
    }

    fn router(initial: &str) -> Router<(), &'static str> {
        Router::new(
            vec![Route::new("/a", "a"), Route::new("/b", "b")],
            initial,
            &(),
        )
        .expect("valid test routes")
    }

    fn control(app: &App, page: PageId, key: &str) -> El {
        app.memory.focus::<App>(
            page,
            key,
            el().size(120.0, 30.0)
                .focusable(true)
                .on_press(|_: &mut App| {}),
        )
    }

    fn page_content(app: &App, page: PageId) -> El {
        let controls = match app.router.location() {
            Some("/a") => col()
                .gap(8.0)
                .child(control(app, page, "a-action"))
                .child(control(app, page, "a-other")),
            Some("/b") => col().child(control(app, page, app.b_focus_key)),
            _ => col(),
        };
        col().w_full().h(700.0).child(controls)
    }

    fn view(app: &App, cx: &mut Cx<App>) -> El {
        cx.no_focus_rescue();
        let page = app.router.page_id().expect("active page has an identity");
        let scroll_key = format!("scroll-{page}");
        let seen = Rc::clone(&app.seen_scroll);
        let viewport = col()
            .size(280.0, 140.0)
            .scroll(ScrollSpec::default())
            .child(page_content(app, page))
            .chain_scroll_offset(move |pos: ScrollPos| seen.set(pos.offset[1]));
        let viewport = app.memory.scroll::<App>(page, &scroll_key, viewport);
        col().size(300.0, 180.0).child(viewport)
    }

    fn runtime() -> Runtime<App> {
        let state = App {
            router: router("/a"),
            memory: PageMemory::new(),
            seen_scroll: Rc::new(Cell::new(0.0)),
            b_focus_key: "b-action",
        };
        let mut rt = Runtime::new(state, view, (300.0, 180.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    fn scroll(rt: &mut Runtime<App>, key: &str, y: f32) {
        rt.update(|_, tx| tx.scroll_to_y(key, y));
        rt.frame(0.0);
    }

    fn focus(rt: &mut Runtime<App>, key: &str) {
        rt.update(|_, tx| tx.focus(key, true));
        rt.frame(0.0);
    }

    fn back(rt: &mut Runtime<App>) {
        rt.update(|s, _| {
            s.router.back(&()).expect("back is available");
        });
        rt.frame(0.0);
    }

    fn forward(rt: &mut Runtime<App>) {
        rt.update(|s, _| {
            s.router.forward(&()).expect("forward is available");
        });
        rt.frame(0.0);
    }

    #[test]
    fn restores_scroll_and_focus_independently_for_each_page() {
        let mut rt = runtime();
        let a_scroll = format!("scroll-{}", rt.state.router.page_id().unwrap());
        focus(&mut rt, "a-action");
        scroll(&mut rt, &a_scroll, 140.0);
        assert!((rt.state.seen_scroll.get() - 140.0).abs() < 1.0);
        focus(&mut rt, "a-other");

        rt.update(|s, _| {
            s.router.go("/b", &()).expect("valid destination");
        });
        rt.frame(0.0);
        let b_scroll = format!("scroll-{}", rt.state.router.page_id().unwrap());
        assert_ne!(a_scroll, b_scroll);
        assert_eq!(rt.presented_focus_key(), None);
        assert!(rt.state.seen_scroll.get().abs() < 1.0);

        scroll(&mut rt, &b_scroll, 70.0);
        assert!((rt.state.seen_scroll.get() - 70.0).abs() < 1.0);
        focus(&mut rt, "b-action");
        assert_eq!(rt.presented_focus_key(), Some("b-action"));

        back(&mut rt);
        assert_eq!(rt.state.router.location(), Some("/a"));
        assert!((rt.state.seen_scroll.get() - 140.0).abs() < 1.0);
        assert_eq!(rt.presented_focus_key(), Some("a-other"));

        forward(&mut rt);
        assert_eq!(rt.state.router.location(), Some("/b"));
        assert!((rt.state.seen_scroll.get() - 70.0).abs() < 1.0);
        assert_eq!(rt.presented_focus_key(), Some("b-action"));
    }

    #[test]
    fn resize_does_not_steal_focus_and_other_page_does_not_restore_it() {
        let mut rt = runtime();
        rt.state.b_focus_key = "a-other";
        focus(&mut rt, "a-other");
        assert_eq!(rt.presented_focus_key(), Some("a-other"));

        rt.update(|_, tx| tx.blur());
        rt.frame(0.0);
        assert_eq!(rt.presented_focus_key(), None);

        rt.set_viewport((420.0, 260.0), 1.0);
        rt.frame(0.0);
        assert_eq!(
            rt.presented_focus_key(),
            None,
            "resizing must not restore remembered page focus"
        );

        rt.update(|s, _| {
            s.router.go("/b", &()).expect("valid destination");
        });
        rt.frame(0.0);
        assert_eq!(rt.state.router.location(), Some("/b"));
        assert_eq!(
            rt.presented_focus_key(),
            None,
            "another page must not restore this page's control, even with the same key"
        );
    }

    #[test]
    fn clear_discards_remembered_scroll_and_focus() {
        let mut rt = runtime();
        let scroll_key = format!("scroll-{}", rt.state.router.page_id().unwrap());
        focus(&mut rt, "a-action");
        scroll(&mut rt, &scroll_key, 150.0);
        assert!((rt.state.seen_scroll.get() - 150.0).abs() < 1.0);

        rt.update(|s, _| {
            s.router.go("/b", &()).expect("valid destination");
        });
        rt.frame(0.0);
        rt.frame(1.0); // Let Rune unmount the outgoing viewport before revisiting it.
        rt.update(|s, _| s.memory.clear());
        rt.frame(0.0);

        back(&mut rt);
        assert_eq!(rt.state.router.location(), Some("/a"));
        let control = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("a-action"))
            .unwrap();
        assert!(control.scrolled[1].abs() < 1.0);
        assert_eq!(rt.presented_focus_key(), None);
    }

    #[test]
    fn memory_is_bounded_and_deduplicates_repeated_updates() {
        let mut router = router("/a");
        let memory = PageMemory::new();
        let first = router.page_id().unwrap();
        for y in [10.0, 20.0, 30.0] {
            memory
                .inner
                .borrow_mut()
                .remember_scroll(first, "feed", [0.0, y]);
        }
        for ring in [true, false, false] {
            memory.inner.borrow_mut().remember_focus(first, "row", ring);
        }
        {
            let inner = memory.inner.borrow();
            assert_eq!(inner.pages.len(), 1);
            assert_eq!(inner.order.len(), 1);
            let entry = &inner.pages[&first];
            assert_eq!(entry.scroll.len(), 1);
            assert_eq!(entry.scroll_order.len(), 1);
            assert_eq!(entry.scroll["feed"], [0.0, 30.0]);
            let focus = entry.focus.as_ref().unwrap();
            assert_eq!(focus.key, "row");
            assert!(!focus.ring);
        }

        // More distinct viewport keys than one page retains.
        let memory = PageMemory::new();
        for index in 0..(MAX_SCROLL_KEYS + 6) {
            let key = format!("list-{index}");
            memory
                .inner
                .borrow_mut()
                .remember_scroll(first, &key, [0.0, index as f32]);
        }
        {
            let inner = memory.inner.borrow();
            let entry = &inner.pages[&first];
            assert_eq!(entry.scroll.len(), MAX_SCROLL_KEYS);
            assert!(!entry.scroll.contains_key("list-0"));
            assert!(
                entry
                    .scroll
                    .contains_key(&format!("list-{MAX_SCROLL_KEYS}"))
            );
        }

        // More distinct page visits than retained pages.
        let memory = PageMemory::new();
        let mut oldest = None;
        let mut newest = first;
        for index in 0..(MAX_PAGES + 6) {
            let page = router.page_id().unwrap();
            oldest.get_or_insert(page);
            newest = page;
            memory
                .inner
                .borrow_mut()
                .remember_scroll(page, "feed", [0.0, index as f32]);
            memory.inner.borrow_mut().remember_focus(page, "row", false);
            router
                .go(format!("/a?visit={index}"), &())
                .expect("valid visit");
        }
        let inner = memory.inner.borrow();
        assert_eq!(inner.pages.len(), MAX_PAGES);
        assert_eq!(inner.order.len(), MAX_PAGES);
        assert!(!inner.pages.contains_key(&oldest.unwrap()));
        assert!(inner.pages.contains_key(&newest));

        drop(inner);
        memory.clear();
        let inner = memory.inner.borrow();
        assert!(inner.pages.is_empty());
        assert!(inner.order.is_empty());
    }
}
