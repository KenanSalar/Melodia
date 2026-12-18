//! The recent searches' callbacks.

use std::rc::Rc;

use async_compat::Compat;
use slint::ComponentHandle;

use crate::ui::search::fetch::push_recent_rows_to_slint;
use crate::ui::undo::{Removal, UndoWindow};
use tunebirch_app::library;
use tunebirch_app::state::AppState;
use tunebirch_core::error::{AppError, describe};
use tunebirch_ui::{AppWindow, Search};

/// What Clear all took, newest first.
pub struct RecentClearUndo {
    cleared: Vec<String>,
}

impl RecentClearUndo {
    /// A second Clear all inside the window took only what was searched since the first, which
    /// is newer, so it goes in front rather than replacing the older hold.
    pub fn absorb(&mut self, newer: Self) {
        let older = std::mem::replace(&mut self.cleared, newer.cleared);
        self.cleared.extend(older);
    }

    pub async fn restore(
        self,
        state: &AppState,
        weak: &slint::Weak<AppWindow>,
    ) -> Result<(), AppError> {
        let rows = library::search::restore_search_history(state, self.cleared).await?;
        push_recent_rows_to_slint(weak, rows);
        Ok(())
    }
}

pub(super) fn wire(ui: &AppWindow, state: &AppState, undo: &Rc<UndoWindow>) {
    let g = ui.global::<Search>();
    let weak = ui.as_weak();

    // A pick fills the box and goes through the usual debounce, so its commit re-adds the term
    // to the history like any other.
    {
        let weak = weak.clone();
        g.on_recent_pick(move |term| {
            let Some(ui) = weak.upgrade() else { return };
            let g = ui.global::<Search>();
            g.set_query(term);
            g.set_debounce_tick_pending(g.get_debounce_tick_pending() + 1);
        });
    }
    {
        let s = state.clone();
        let weak = weak.clone();
        g.on_recent_remove(move |term| {
            let s = s.clone();
            let weak = weak.clone();
            let term = term.to_string();
            s.runtime.clone().spawn(async move {
                match library::search::remove_search_history(&s, term).await {
                    Ok(rows) => push_recent_rows_to_slint(&weak, rows),
                    Err(e) => log::warn!("search::remove_history: {}", describe(&e)),
                }
            });
        });
    }
    {
        let s = state.clone();
        let weak = weak.clone();
        let undo = undo.clone();
        g.on_recent_clear(move || {
            let s = s.clone();
            let weak = weak.clone();
            let undo = undo.clone();
            // On the UI thread, where the undo slot lives.
            let spawned = slint::spawn_local(Compat::new(async move {
                let cleared = match library::search::clear_search_history(&s).await {
                    Ok(cleared) => cleared,
                    Err(e) => {
                        log::warn!("search::clear_history: {}", describe(&e));
                        return;
                    }
                };
                push_recent_rows_to_slint(&weak, Vec::new());
                if !cleared.is_empty() {
                    undo.offer(Removal::RecentSearches(RecentClearUndo { cleared }));
                }
            }));
            if let Err(e) = spawned {
                log::warn!("search::clear_history spawn_local: {}", describe(&e));
            }
        });
    }
}
