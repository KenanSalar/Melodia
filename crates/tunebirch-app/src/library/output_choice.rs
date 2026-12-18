//! The output choice: picked in the Output card, switched by Make Bit-Perfect, and pointed by the
//! reclaim at a device listed under a new id. Each writer edits [`AppState::output_choice`] and
//! aims through its latest value on the blocking pool, since an aim opens a device.
//!
//! An aim at a device with no record first moves it the settings it kept under an old id, so the
//! engine and every card see them from their first paint after it.

use crate::library;
use crate::library::device_identity;
use crate::state::AppState;
use tunebirch_engine::player::engine::backend::OutputChoice;
use tunebirch_playback::player::playback::output::{OutputDevice, OutputMode};

/// Aims the engine at the choice as last picked and persists it.
pub fn apply(state: &AppState) {
    let task_state = state.clone();
    state.persist_blocking("persist output choice", move |paths| {
        let state = task_state;
        state.output_choice.apply_latest(OutputChoice::clone, |choice| {
            adopt_unrecorded(&state, &choice);
            library::playback::player_set_output_choice(&state.playback_ctx(), choice.clone());
            library::settings::set_output_choice(paths, &choice)
        })
    });
}

/// Make Bit-Perfect from shared output: exclusive, as the chip would pick, then the reset.
///
/// **One task, the claim first.** The reset keeps the volume only where the claim carries it on the
/// device, which it can't know before the claim opens. Run first, it raises the voices to full and
/// the claim opens at that level, which on a device a release in this run put back is the device
/// raised to full.
pub fn switch_to_bit_perfect(state: &AppState) {
    state.output_choice.picked().mode = OutputMode::Exclusive;
    let task_state = state.clone();
    state.persist_blocking("persist bit-perfect switch", move |paths| {
        let state = task_state;
        state.output_choice.apply_latest(OutputChoice::clone, |choice| {
            adopt_unrecorded(&state, &choice);
            // After the adoption, which can bring a crossfeed along.
            library::crossfeed::switch_off(&state, choice.heard_device().map(str::to_owned));
            let ctx = state.playback_ctx();
            library::playback::player_set_output_choice(&ctx, choice.clone());
            let volume = library::playback::player_make_bit_perfect(&ctx);
            library::settings::switch_to_bit_perfect(paths, &choice, volume)
        })
    });
}

/// Recognizes the devices `listed`, and where the chosen one is among them under a new id, points
/// the choice there and aims at it. Blocking: it writes the settings it moves.
pub(crate) fn recognize(state: &AppState, listed: &[OutputDevice]) {
    let chosen = state.output_choice.picked().device.clone();
    let adopted = device_identity::recognize(state, listed, chosen.as_deref());
    let Some(moved) = adopted.into_iter().find(|adoption| chosen.as_ref() == Some(&adoption.from))
    else {
        return;
    };
    {
        let mut choice = state.output_choice.picked();
        // A pick that landed meanwhile is the user's, and stands.
        if choice.device != chosen {
            return;
        }
        choice.device = Some(moved.to);
    }
    apply(state);
}

/// Where `choice` names a device with no record, moves it the settings it kept under an old id. A
/// recorded device kept them under the id it has, which spares the listing.
fn adopt_unrecorded(state: &AppState, choice: &OutputChoice) {
    if !library::playback::DEVICE_HARDWARE_SUPPORTED {
        return;
    }
    let Some(device) = choice.device.as_deref() else { return };
    if state.device_records.picked().contains_key(device) {
        return;
    }
    device_identity::recognize(state, &library::playback::output_devices(), Some(device));
}
