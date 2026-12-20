//! Visited route stacks and desktop back/forward traversal.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_PAGE_ID: AtomicU64 = AtomicU64::new(1);

/// Opaque identity for one page instance in a committed route stack.
///
/// Identities are unique across live routers in the process, are never derived
/// from locations and are not persisted. Restoring or resetting history issues
/// fresh identities for every restored stack node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageId(u64);

impl PageId {
    fn next() -> Self {
        Self(NEXT_PAGE_ID.fetch_add(1, Ordering::Relaxed))
    }
}

impl fmt::Display for PageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "page-{}", self.0)
    }
}

/// Navigation action that can change the committed history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Go,
    Push,
    Replace,
    Pop,
    Back,
    Forward,
    Reset,
}

/// One page in a persisted route stack.
///
/// Parent links are shared between stacks, so appending or popping a page only
/// allocates one node instead of copying the whole stack.
#[derive(Debug)]
struct StackNode {
    id: PageId,
    parent: Option<Arc<StackNode>>,
    location: String,
}

impl StackNode {
    fn new(parent: Option<Arc<StackNode>>, location: String) -> Arc<Self> {
        Arc::new(Self {
            id: PageId::next(),
            parent,
            location,
        })
    }
}

/// Committed visit stacks plus the cursor of the active visit.
#[derive(Debug, Default)]
pub(crate) struct History {
    visits: Vec<Arc<StackNode>>,
    cursor: usize,
}

impl History {
    /// Returns the identity of the active stack node, if any.
    pub(crate) fn current_id(&self) -> Option<PageId> {
        self.current().map(|node| node.id)
    }

    /// Returns the location a traversal would activate, or `None` when the
    /// action is not traversable or has no available target.
    pub(crate) fn target(&self, action: Action) -> Option<&str> {
        match action {
            Action::Pop => self
                .current()
                .and_then(|node| node.parent.as_deref())
                .map(|node| node.location.as_str()),
            Action::Back => self
                .cursor
                .checked_sub(1)
                .and_then(|index| self.visits.get(index))
                .map(|node| node.location.as_str()),
            Action::Forward => self
                .cursor
                .checked_add(1)
                .and_then(|index| self.visits.get(index))
                .map(|node| node.location.as_str()),
            Action::Go | Action::Push | Action::Replace | Action::Reset => None,
        }
    }

    /// Applies a navigation after the caller has validated its target and
    /// guards. Unavailable traversal actions are retained as no-ops.
    pub(crate) fn commit(&mut self, action: Action, parents: Vec<String>, location: &str) {
        match action {
            Action::Go => {
                let leaf = Self::build_stack(parents, location);
                self.push_visit(leaf);
            }
            Action::Push => {
                let parent = self.current().cloned();
                let leaf = StackNode::new(parent, location.to_owned());
                self.push_visit(leaf);
            }
            Action::Replace => {
                self.visits.truncate(self.cursor + 1);
                let parent = self.visits.get(self.cursor).map(|node| node.parent.clone());
                if let Some(parent) = parent {
                    self.visits[self.cursor] = StackNode::new(parent, location.to_owned());
                } else {
                    self.visits.push(StackNode::new(None, location.to_owned()));
                    self.cursor = 0;
                }
            }
            Action::Pop => {
                if let Some(parent) = self.current().and_then(|node| node.parent.clone()) {
                    self.push_visit(parent);
                }
            }
            Action::Back => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                }
            }
            Action::Forward => {
                if self.cursor + 1 < self.visits.len() {
                    self.cursor += 1;
                }
            }
            Action::Reset => {
                self.clear();
                let leaf = Self::build_stack(parents, location);
                self.push_visit(leaf);
            }
        }
    }

    /// Discards all visits and remembered stacks.
    pub(crate) fn clear(&mut self) {
        self.visits.clear();
        self.cursor = 0;
    }

    /// Returns the active visit cursor.
    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }

    /// Returns every committed visit stack from root to leaf.
    pub(crate) fn stacks(&self) -> impl ExactSizeIterator<Item = Vec<&str>> {
        self.visits.iter().map(|leaf| {
            let mut stack = Vec::new();
            let mut node = Some(leaf.as_ref());
            while let Some(current) = node {
                stack.push(current.location.as_str());
                node = current.parent.as_deref();
            }
            stack.reverse();
            stack
        })
    }

    /// Rebuilds history from root-to-leaf stacks with fresh identities.
    ///
    /// Snapshots only store locations, so equal locations in different visits
    /// or at different positions must not be conflated into one node.
    pub(crate) fn from_stacks(stacks: Vec<Vec<String>>, cursor: usize) -> Self {
        if stacks.is_empty() {
            return Self::default();
        }
        let mut visits = Vec::with_capacity(stacks.len());
        for stack in stacks {
            let mut node = None;
            for location in stack {
                node = Some(StackNode::new(node, location));
            }
            if let Some(leaf) = node {
                visits.push(leaf);
            }
        }
        Self { visits, cursor }
    }

    fn current(&self) -> Option<&Arc<StackNode>> {
        self.visits.get(self.cursor)
    }

    fn build_stack(parents: Vec<String>, location: &str) -> Arc<StackNode> {
        let mut node = None;
        for parent in parents {
            node = Some(StackNode::new(node, parent));
        }
        StackNode::new(node, location.to_owned())
    }

    fn push_visit(&mut self, leaf: Arc<StackNode>) {
        self.visits.truncate(self.cursor + 1);
        self.visits.push(leaf);
        self.cursor = self.visits.len() - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locations(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    fn go(history: &mut History, stack: &[&str], location: &str) {
        history.commit(Action::Go, locations(stack), location);
    }

    #[test]
    fn pop_creates_visit_and_restores_query_route() {
        let mut history = History::default();
        go(
            &mut history,
            &["/users", "/users?page=2"],
            "/users/42?edit=1",
        );

        assert_eq!(history.target(Action::Pop), Some("/users?page=2"));
        assert_eq!(history.target(Action::Back), None);
        assert_eq!(history.target(Action::Forward), None);

        history.commit(Action::Pop, Vec::new(), "");
        assert_eq!(history.target(Action::Pop), Some("/users"));
        assert_eq!(history.target(Action::Back), Some("/users/42?edit=1"));
        assert_eq!(history.target(Action::Forward), None);

        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.target(Action::Pop), Some("/users?page=2"));
        assert_eq!(history.target(Action::Back), None);
        assert_eq!(history.target(Action::Forward), Some("/users?page=2"));

        history.commit(Action::Forward, Vec::new(), "");
        history.commit(Action::Pop, Vec::new(), "");
        assert_eq!(history.target(Action::Pop), None);
        assert_eq!(history.target(Action::Back), Some("/users?page=2"));
        assert_eq!(history.target(Action::Forward), None);
    }

    #[test]
    fn push_preserves_query_parent_after_pop() {
        let mut history = History::default();
        go(
            &mut history,
            &["/root", "/root?tab=2"],
            "/root/child?edit=1",
        );

        history.commit(Action::Pop, Vec::new(), "");
        history.commit(Action::Push, Vec::new(), "/root/child?edit=2");
        assert_eq!(history.target(Action::Pop), Some("/root?tab=2"));

        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.target(Action::Pop), Some("/root"));
        assert_eq!(history.target(Action::Forward), Some("/root/child?edit=2"));
        history.commit(Action::Forward, Vec::new(), "");
        assert_eq!(history.target(Action::Pop), Some("/root?tab=2"));
    }

    #[test]
    fn push_appends_leaf_and_truncates_forward() {
        let mut history = History::default();
        history.commit(Action::Push, Vec::new(), "/root");
        assert_eq!(history.target(Action::Pop), None);
        assert_eq!(history.target(Action::Back), None);

        history.commit(Action::Push, Vec::new(), "/root/next?x=1");
        assert_eq!(history.target(Action::Pop), Some("/root"));
        assert_eq!(history.target(Action::Back), Some("/root"));

        history.commit(Action::Push, Vec::new(), "/root/next/deep");
        assert_eq!(history.target(Action::Pop), Some("/root/next?x=1"));

        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.target(Action::Pop), Some("/root"));
        assert_eq!(history.target(Action::Forward), Some("/root/next/deep"));

        history.commit(Action::Push, Vec::new(), "/root/other");
        assert_eq!(history.target(Action::Forward), None);
        assert_eq!(history.target(Action::Pop), Some("/root/next?x=1"));
        assert_eq!(history.target(Action::Back), Some("/root/next?x=1"));
    }

    #[test]
    fn go_truncates_forward_branch() {
        let mut history = History::default();
        go(&mut history, &["/a"], "/a/one");
        go(&mut history, &["/b", "/b/child"], "/b/child/leaf");
        assert_eq!(history.target(Action::Pop), Some("/b/child"));
        assert_eq!(history.target(Action::Back), Some("/a/one"));
        assert_eq!(history.target(Action::Forward), None);

        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.target(Action::Forward), Some("/b/child/leaf"));

        go(&mut history, &["/c", "/c/d"], "/c/d?tab=2");
        assert_eq!(history.target(Action::Forward), None);
        assert_eq!(history.target(Action::Back), Some("/a/one"));
        assert_eq!(history.target(Action::Pop), Some("/c/d"));

        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.target(Action::Forward), Some("/c/d?tab=2"));
    }

    #[test]
    fn replace_swaps_top_without_adding_visit_and_truncates_forward() {
        let mut history = History::default();
        history.commit(Action::Replace, Vec::new(), "/only");
        assert_eq!(history.target(Action::Pop), None);
        assert_eq!(history.target(Action::Back), None);

        history.commit(Action::Push, Vec::new(), "/only/child");
        history.commit(Action::Replace, Vec::new(), "/only/replaced");
        assert_eq!(history.target(Action::Pop), Some("/only"));
        assert_eq!(history.target(Action::Back), Some("/only"));
        assert_eq!(history.target(Action::Forward), None);

        let mut history = History::default();
        go(&mut history, &[], "/a");
        go(&mut history, &["/a"], "/a/b");
        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.target(Action::Forward), Some("/a/b"));

        history.commit(Action::Replace, Vec::new(), "/a/c");
        assert_eq!(history.target(Action::Forward), None);
        assert_eq!(history.target(Action::Back), None);
        assert_eq!(history.target(Action::Pop), None);

        history.commit(Action::Push, Vec::new(), "/a/c/leaf");
        assert_eq!(history.target(Action::Pop), Some("/a/c"));

        let mut history = History::default();
        go(&mut history, &["/root"], "/root/one");
        go(&mut history, &["/root"], "/root/two");
        history.commit(Action::Replace, Vec::new(), "/root/three");
        assert_eq!(history.target(Action::Pop), Some("/root"));
        assert_eq!(history.target(Action::Back), Some("/root/one"));
        assert_eq!(history.target(Action::Forward), None);

        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.target(Action::Forward), Some("/root/three"));
    }

    #[test]
    fn reset_discards_history_before_building_stack() {
        let mut history = History::default();
        go(&mut history, &[], "/old");
        go(&mut history, &["/old"], "/old/next");
        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.target(Action::Forward), Some("/old/next"));

        history.commit(
            Action::Reset,
            locations(&["/root", "/root/section"]),
            "/root/section/page?ref=reset",
        );
        assert_eq!(history.target(Action::Back), None);
        assert_eq!(history.target(Action::Forward), None);
        assert_eq!(history.target(Action::Pop), Some("/root/section"));

        go(&mut history, &[], "/new");
        assert_eq!(
            history.target(Action::Back),
            Some("/root/section/page?ref=reset")
        );
        assert_eq!(history.target(Action::Pop), None);
    }

    #[test]
    fn pop_creates_visit_and_truncates_forward() {
        let mut history = History::default();
        go(&mut history, &["/a"], "/a/b");
        go(&mut history, &["/a"], "/a/c");
        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.target(Action::Forward), Some("/a/c"));

        history.commit(Action::Pop, Vec::new(), "");
        assert_eq!(history.target(Action::Forward), None);
        assert_eq!(history.target(Action::Back), Some("/a/b"));
        assert_eq!(history.target(Action::Pop), None);

        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.target(Action::Pop), Some("/a"));
    }

    #[test]
    fn clear_and_unavailable_traversals_have_no_target() {
        let mut history = History::default();
        for action in [Action::Go, Action::Push, Action::Replace, Action::Reset] {
            assert_eq!(history.target(action), None);
        }
        assert_eq!(history.target(Action::Pop), None);
        assert_eq!(history.target(Action::Back), None);
        assert_eq!(history.target(Action::Forward), None);

        go(&mut history, &["/a"], "/a/b");
        for action in [Action::Go, Action::Push, Action::Replace, Action::Reset] {
            assert_eq!(history.target(action), None);
        }
        history.clear();
        assert_eq!(history.target(Action::Pop), None);
        assert_eq!(history.target(Action::Back), None);
        assert_eq!(history.target(Action::Forward), None);

        go(&mut history, &["/root"], "/root/child");
        assert_eq!(history.target(Action::Pop), Some("/root"));
        assert_eq!(history.target(Action::Back), None);
    }

    #[test]
    fn stacks_and_rebuild_roundtrip_with_fresh_distinct_identities() {
        let mut history = History::default();
        go(&mut history, &["/", "/a"], "/a/one?tab=2");
        history.commit(Action::Push, Vec::new(), "/b");
        assert_eq!(
            history.stacks().collect::<Vec<_>>(),
            vec![
                vec!["/", "/a", "/a/one?tab=2"],
                vec!["/", "/a", "/a/one?tab=2", "/b"],
            ]
        );
        let old_leaf = history.current_id().unwrap();

        let stacks = vec![
            locations(&["/", "/a"]),
            locations(&["/", "/a", "/b"]),
            locations(&["/c"]),
        ];
        let rebuilt = History::from_stacks(stacks, 1);
        assert_eq!(rebuilt.cursor(), 1);
        assert_eq!(
            rebuilt.stacks().collect::<Vec<_>>(),
            vec![vec!["/", "/a"], vec!["/", "/a", "/b"], vec!["/c"]]
        );
        assert_ne!(rebuilt.visits[0].id, rebuilt.visits[1].id);
        assert_ne!(
            rebuilt.visits[0].parent.as_ref().unwrap().id,
            rebuilt.visits[1]
                .parent
                .as_ref()
                .unwrap()
                .parent
                .as_ref()
                .unwrap()
                .id
        );
        assert!(rebuilt.visits[2].parent.is_none());
        assert_ne!(rebuilt.current_id(), Some(old_leaf));
        assert_eq!(rebuilt.target(Action::Back), Some("/a"));
        assert_eq!(rebuilt.target(Action::Forward), Some("/c"));
        assert_eq!(rebuilt.target(Action::Pop), Some("/a"));

        let equal = History::from_stacks(vec![locations(&["/", "/a"]), locations(&["/", "/a"])], 1);
        assert_ne!(equal.visits[0].id, equal.visits[1].id);
        assert_ne!(
            equal.visits[0].parent.as_ref().unwrap().id,
            equal.visits[1].parent.as_ref().unwrap().id
        );

        let duplicate_stack = History::from_stacks(vec![locations(&["/same", "/same"])], 0);
        assert_ne!(
            duplicate_stack.current_id().unwrap(),
            duplicate_stack.visits[0].parent.as_ref().unwrap().id
        );

        let empty = History::from_stacks(Vec::new(), 0);
        assert_eq!(empty.cursor(), 0);
        assert_eq!(empty.stacks().len(), 0);
    }

    #[test]
    fn page_identities_stay_attached_to_stack_nodes() {
        let mut history = History::default();
        go(&mut history, &[], "/root");
        let root = history.current_id().unwrap();

        history.commit(Action::Push, Vec::new(), "/root");
        let pushed = history.current_id().unwrap();
        assert_ne!(pushed, root);

        history.commit(Action::Pop, Vec::new(), "");
        assert_eq!(history.current_id(), Some(root));
        history.commit(Action::Back, Vec::new(), "");
        assert_eq!(history.current_id(), Some(pushed));
        history.commit(Action::Forward, Vec::new(), "");
        assert_eq!(history.current_id(), Some(root));

        history.commit(Action::Replace, Vec::new(), "/root");
        let replaced = history.current_id().unwrap();
        assert_ne!(replaced, root);

        history.commit(Action::Reset, locations(&["/root"]), "/root");
        let reset = history.current_id().unwrap();
        assert_ne!(reset, replaced);
        assert_ne!(reset, root);

        let mut duplicated = History::default();
        go(&mut duplicated, &["/same"], "/same");
        let leaf = duplicated.current_id().unwrap();
        let parent = duplicated.visits[0].parent.as_ref().unwrap().id;
        assert_ne!(leaf, parent);
    }
}
