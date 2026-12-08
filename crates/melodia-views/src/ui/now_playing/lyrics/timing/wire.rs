//! The editor's callbacks, each reaching the open session through Now Playing's state.

use std::rc::Rc;

use slint::ComponentHandle;

use super::super::NowPlayingState;
use super::{open_editor, rows};
use crate::ui::undo::UndoWindow;
use melodia_core::entities::lyrics::NudgeStep;
use melodia_core::error::AppError;
use melodia_ui::{AppWindow, LyricsTiming};

pub(crate) fn wire_timing(ui: &AppWindow, np_state: &Rc<NowPlayingState>, undo: &Rc<UndoWindow>) {
    let global = ui.global::<LyricsTiming>();
    let weak = ui.as_weak();

    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_open_editor(move || open_editor(&weak, &np));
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
        global.on_step(move |row, direction| {
            let (Some(ui), Some(row)) = (weak.upgrade(), index_of(row)) else { return };
            np.lyrics.timing.edit(&ui, &np.lyrics, |session| {
                session.pick_row(row);
                session.draft.step(row, step_of(direction))
            });
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_set_time(move |row, text| {
            let (Some(ui), Some(row)) = (weak.upgrade(), index_of(row)) else { return };
            np.lyrics.timing.edit(&ui, &np.lyrics, |session| {
                session.pick_row(row);
                session.draft.set_time(row, typed_time(&text)?)
            });
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_pick_word(move |word| {
            let (Some(ui), Some(word)) = (weak.upgrade(), index_of(word)) else { return };
            np.lyrics.timing.pick_word(&ui, word);
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_step_word(move |word, direction| {
            let (Some(ui), Some(word)) = (weak.upgrade(), index_of(word)) else { return };
            np.lyrics.timing.edit(&ui, &np.lyrics, |session| {
                let Some(row) = session.selected else { return Ok(()) };
                session.word = Some(word);
                session.draft.step_word(row, word, step_of(direction))
            });
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_set_word_time(move |word, text| {
            let (Some(ui), Some(word)) = (weak.upgrade(), index_of(word)) else { return };
            np.lyrics.timing.edit(&ui, &np.lyrics, |session| {
                let Some(row) = session.selected else { return Ok(()) };
                session.word = Some(word);
                session.draft.set_word_time(row, word, typed_time(&text)?)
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
        global.on_set_now(move |row, word| {
            let (Some(ui), Some(row)) = (weak.upgrade(), index_of(row)) else { return };
            np.lyrics.timing.set_now(&ui, &np.lyrics, row, index_of(word));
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

/// A row, word or byte as Slint's `int` carries it, `-1` and below meaning none.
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
