//! The editor's callbacks, each reaching the open session through Now Playing's state.

use std::rc::Rc;

use slint::ComponentHandle;

use super::super::NowPlayingState;
use super::{await_reload, open_editor, playing_track, rows};
use crate::ui::undo::UndoWindow;
use tunebirch_core::entities::lyrics::NudgeStep;
use tunebirch_core::error::AppError;
use tunebirch_ui::{AppWindow, LyricsTiming};

pub(crate) fn wire_timing(ui: &AppWindow, np_state: &Rc<NowPlayingState>, undo: &Rc<UndoWindow>) {
    let global = ui.global::<LyricsTiming>();
    let weak = ui.as_weak();

    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_open_editor(move || {
            if let Some(track) = playing_track(&np) {
                open_editor(&weak, &np, track.id);
            }
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_open_on_track(move |track_id| open_editor(&weak, &np, i64::from(track_id)));
    }
    {
        let np = np_state.clone();
        global.on_open_on_reload(move |track_id| await_reload(&np, i64::from(track_id)));
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_select(move |row| {
            let (Some(ui), Some(row)) = (weak.upgrade(), index_of(row)) else { return };
            np.lyrics.timing.select(&ui, row);
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_toggle_words(move |row| {
            let (Some(ui), Some(row)) = (weak.upgrade(), index_of(row)) else { return };
            np.lyrics.timing.toggle_words(&ui, &np.lyrics, row);
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_step(move |row, direction| {
            let (Some(ui), Some(row)) = (weak.upgrade(), index_of(row)) else { return };
            np.lyrics.timing.edit_at(&ui, &np.lyrics, row, |picked, draft| {
                picked.step(draft, step_of(direction))
            });
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_set_time(move |row, text| {
            let (Some(ui), Some(row)) = (weak.upgrade(), index_of(row)) else { return };
            np.lyrics.timing.edit_at(&ui, &np.lyrics, row, |picked, draft| {
                picked.set_time(draft, typed_time(&text)?)
            });
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_edit_text(move |row, text, cursor| {
            let (Some(ui), Some(row)) = (weak.upgrade(), index_of(row)) else { return };
            let cursor = index_of(cursor).unwrap_or_default();
            np.lyrics.timing.edit_text(&ui, &np.lyrics, row, &text, cursor);
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_set_now(move |row| {
            let (Some(ui), Some(row)) = (weak.upgrade(), index_of(row)) else { return };
            np.lyrics.timing.set_now(&ui, &np.lyrics, row);
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_play_from(move |row| {
            let (Some(ui), Some(row)) = (weak.upgrade(), index_of(row)) else { return };
            np.lyrics.timing.play_from(&ui, &np.lyrics, row);
        });
    }
    {
        let (weak, np, undo) = (weak.clone(), np_state.clone(), undo.clone());
        global.on_close(move || {
            let Some(ui) = weak.upgrade() else { return };
            np.lyrics.timing.close(&ui, &np.lyrics, &undo, Rc::downgrade(&np));
        });
    }
    {
        let np = np_state.clone();
        global.on_save(move || {
            let Some(ui) = weak.upgrade() else { return };
            np.lyrics.timing.save(&ui, &np);
        });
    }
}

/// A row or byte as Slint's `int` carries it, `-1` and below meaning none.
fn index_of(index: i32) -> Option<usize> {
    usize::try_from(index).ok()
}

fn step_of(direction: i32) -> NudgeStep {
    if direction < 0 { NudgeStep::Earlier } else { NudgeStep::Later }
}

fn typed_time(text: &str) -> Result<i64, AppError> {
    rows::parsed(text)
        .ok_or_else(|| AppError::validation_msg("A time reads like 1:23.45, minutes then seconds"))
}
