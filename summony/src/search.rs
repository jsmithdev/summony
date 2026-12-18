//! Search results state (D4/D5): incremental engine events → a display
//! order, deduped list with a preserved selection.
//!
//! Pure and GTK-free so the merge/sort/selection logic is unit-testable
//! headless; the UI (`ui.rs`) applies the state to the list model.

use std::collections::HashMap;

use modron::{Action, Item};

/// The results list state (D5).
#[derive(Default)]
pub struct ResultsState {
    /// Items in display order.
    items: Vec<Item>,
    /// The selected item's id (D4: selection survives incremental updates).
    selected_id: Option<String>,
    /// True after the user deliberately moves the selection.
    selection_explicit: bool,
    /// True between [`begin_query`](Self::begin_query) and the first
    /// batch (D5: old results stay on screen until the first new batch
    /// arrives — no empty flash).
    pending: bool,
}

impl ResultsState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a new query (D5). Old results stay visible until the first
    /// batch replaces them.
    pub fn begin_query(&mut self) {
        self.pending = true;
        self.selection_explicit = false;
    }

    /// Merge a provider batch (D5: incremental updates). The first batch
    /// after [`begin_query`](Self::begin_query) replaces the list; later
    /// batches append. The list is deduped and re-sorted after every
    /// batch, so a slow provider's high-score results insert correctly.
    pub fn merge_batch(&mut self, items: Vec<Item>) {
        if self.pending {
            self.items.clear();
            self.selected_id = None;
            self.pending = false;
        }
        self.items.extend(items);
        self.dedupe_and_sort();
        self.resync_selection();
    }

    /// The query finished (D5). If no batch arrived, the stale results
    /// are dropped.
    pub fn done(&mut self) {
        if self.pending {
            self.pending = false;
            self.items.clear();
            self.selected_id = None;
            self.selection_explicit = false;
        }
    }

    /// Move the selection by `delta` (D4: ↑/↓), clamped to the list.
    pub fn move_selection(&mut self, delta: i32) -> Option<usize> {
        if self.items.is_empty() {
            return None;
        }
        let len = self.items.len() as i32;
        let current = self.selected_position().unwrap_or(0) as i32;
        let next = (current + delta).clamp(0, len - 1);
        self.set_selected_position(next as usize);
        Some(next as usize)
    }

    /// Select the item at `pos` (D4), if it exists.
    pub fn set_selected_position(&mut self, pos: usize) {
        if pos < self.items.len() {
            self.selected_id = Some(self.items[pos].id.clone());
            self.selection_explicit = true;
        }
    }

    /// The selected item's position, if the selection is still present.
    pub fn selected_position(&self) -> Option<usize> {
        let id = self.selected_id.as_ref()?;
        self.items.iter().position(|i| &i.id == id)
    }

    /// The selected item, if any (D4).
    pub fn selected_item(&self) -> Option<&Item> {
        self.selected_position().map(|p| &self.items[p])
    }

    /// The items in display order.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Clear the list and selection (D4: after activation, on show).
    pub fn clear(&mut self) {
        self.items.clear();
        self.selected_id = None;
        self.selection_explicit = false;
        self.pending = false;
    }

    /// Dedupe by id (keep the highest score) and sort (score desc,
    /// title asc, id asc) — mirrors `modron::score::rank` ordering.
    fn dedupe_and_sort(&mut self) {
        let mut best: HashMap<String, Item> = HashMap::with_capacity(self.items.len());
        for item in self.items.drain(..) {
            match best.get(&item.id) {
                Some(prev) if prev.score >= item.score => {}
                _ => {
                    best.insert(item.id.clone(), item);
                }
            }
        }
        self.items = best.into_values().collect();
        self.items.sort_by(|a, b| {
            result_priority(&a.action)
                .cmp(&result_priority(&b.action))
                .then_with(|| b.score.total_cmp(&a.score))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
    }

    /// Keep the selection if its item is still present, else select the
    /// first item (D5: selection preserved across incremental updates).
    fn resync_selection(&mut self) {
        if self.items.is_empty() {
            self.selected_id = None;
            return;
        }
        if !self.selection_explicit {
            self.selected_id = Some(self.items[0].id.clone());
            return;
        }
        let still_there = self
            .selected_id
            .as_ref()
            .is_some_and(|id| self.items.iter().any(|i| &i.id == id));
        if !still_there {
            self.selected_id = Some(self.items[0].id.clone());
            self.selection_explicit = false;
        }
    }
}

fn result_priority(action: &Action) -> u8 {
    match action {
        Action::LaunchApp(_) | Action::LaunchAppAction { .. } | Action::OpenFile(_) => 0,
        Action::CopyText(_)
        | Action::CopyClip { .. }
        | Action::OpenUrl(_)
        | Action::RunCommand(_)
        | Action::Custom(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use modron::Action;

    fn item(id: &str, score: f64) -> Item {
        let mut item = Item::new(id, id, Action::Custom(id.to_string()));
        item.score = score;
        item.provider = "p".to_string();
        item
    }

    #[test]
    fn first_batch_replaces_stale_results() {
        let mut s = ResultsState::new();
        s.merge_batch(vec![item("old", 5.0)]);
        s.begin_query();
        // Old results stay visible until the first new batch (D5).
        assert_eq!(s.items().len(), 1);
        s.merge_batch(vec![item("new", 1.0)]);
        assert_eq!(s.items().len(), 1);
        assert_eq!(s.items()[0].id, "new");
    }

    #[test]
    fn later_batches_merge_and_resort() {
        let mut s = ResultsState::new();
        s.begin_query();
        s.merge_batch(vec![item("low", 1.0), item("mid", 5.0)]);
        // A slow provider's high-score batch inserts at the top (D5).
        s.merge_batch(vec![item("high", 9.0)]);
        assert_eq!(
            s.items().iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["high", "mid", "low"]
        );
    }

    #[test]
    fn default_selection_tracks_top_result_across_batches() {
        let mut state = ResultsState::new();
        state.begin_query();
        state.merge_batch(vec![item("a", 5.0), item("b", 1.0)]);
        assert_eq!(state.selected_item().unwrap().id, "a");

        state.merge_batch(vec![item("b", 9.0)]);

        assert_eq!(state.items()[0].id, "b");
        assert_eq!(state.selected_item().unwrap().id, "b");
    }

    #[test]
    fn primary_results_precede_copy_and_search_actions() {
        let mut state = ResultsState::new();
        state.begin_query();
        let mut search = item("search", 100.0);
        search.action = Action::OpenUrl("https://example.com".to_string());
        let mut copy = item("copy", 90.0);
        copy.action = Action::CopyText("value".to_string());
        let mut app = item("app", 1.0);
        app.action = Action::LaunchApp("app.desktop".to_string());
        let mut file = item("file", 2.0);
        file.action = Action::OpenFile("/tmp/file".into());

        state.merge_batch(vec![search, copy, app, file]);

        assert_eq!(
            state
                .items()
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["file", "app", "search", "copy"]
        );
    }

    #[test]
    fn dedupe_keeps_highest_score() {
        let mut s = ResultsState::new();
        s.begin_query();
        s.merge_batch(vec![item("dup", 2.0)]);
        s.merge_batch(vec![item("dup", 8.0), item("other", 1.0)]);
        assert_eq!(s.items().len(), 2);
        assert_eq!(s.items()[0].id, "dup");
        assert_eq!(s.items()[0].score, 8.0);
    }

    #[test]
    fn selection_preserved_across_batches() {
        let mut s = ResultsState::new();
        s.begin_query();
        s.merge_batch(vec![item("a", 9.0), item("b", 5.0), item("c", 1.0)]);
        s.set_selected_position(2); // "c"
        s.merge_batch(vec![item("d", 3.0)]);
        assert_eq!(s.selected_item().unwrap().id, "c");
    }

    #[test]
    fn selection_falls_back_to_first() {
        let mut s = ResultsState::new();
        s.begin_query();
        s.merge_batch(vec![item("a", 9.0), item("b", 5.0)]);
        s.set_selected_position(1); // "b"
        s.begin_query();
        s.merge_batch(vec![item("x", 7.0), item("y", 2.0)]); // "b" gone
        assert_eq!(s.selected_item().unwrap().id, "x");
    }

    #[test]
    fn new_query_selects_top_result_even_if_old_selection_remains() {
        let mut s = ResultsState::new();
        s.begin_query();
        s.merge_batch(vec![item("a", 9.0), item("b", 5.0)]);
        s.set_selected_position(1);

        s.begin_query();
        s.merge_batch(vec![item("b", 1.0), item("x", 7.0)]);

        assert_eq!(s.items()[0].id, "x");
        assert_eq!(s.selected_item().unwrap().id, "x");
    }

    #[test]
    fn done_without_batch_clears_stale_results() {
        let mut s = ResultsState::new();
        s.merge_batch(vec![item("old", 5.0)]);
        s.begin_query();
        s.done(); // the new query matched nothing
        assert!(s.items().is_empty());
        assert!(s.selected_item().is_none());
    }

    #[test]
    fn done_with_batch_keeps_results() {
        let mut s = ResultsState::new();
        s.begin_query();
        s.merge_batch(vec![item("a", 1.0)]);
        s.done();
        assert_eq!(s.items().len(), 1);
    }

    #[test]
    fn move_selection_clamps() {
        let mut s = ResultsState::new();
        s.begin_query();
        s.merge_batch(vec![item("a", 3.0), item("b", 2.0), item("c", 1.0)]);
        assert_eq!(s.selected_position(), Some(0)); // first item preselected
        assert_eq!(s.move_selection(-1), Some(0)); // clamped at the top
        assert_eq!(s.move_selection(5), Some(2)); // clamped at the bottom
        assert_eq!(s.move_selection(-1), Some(1));
        assert_eq!(s.selected_item().unwrap().id, "b");
    }

    #[test]
    fn clear_resets_everything() {
        let mut s = ResultsState::new();
        s.begin_query();
        s.merge_batch(vec![item("a", 1.0)]);
        s.clear();
        assert!(s.items().is_empty());
        assert!(s.selected_item().is_none());
    }
}
