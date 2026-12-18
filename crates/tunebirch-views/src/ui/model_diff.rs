//! `VecModel<T>` swap helpers. `set_vec` fires a `reset()` that rebuilds every visible
//! `ListView` delegate where `set_row_data` keeps the delegate cache, so [`apply_rows_keyed`]
//! writes only the rows that differ wherever the ids line up; [`replace_rows`] is for the callers
//! whose job the replacement is. The comparison is cheap, `slint::Image`'s equality being a
//! pointer compare on the shared buffer.

use slint::{Model, ModelRc, VecModel};

use crate::ui::util;

/// Apply `new_rows` to `vec_model`, preferring per-row `set_row_data` when the two
/// describe the same row identities in the same positions and falling back to `set_vec` on
/// any structural change. `id_of` extracts the identity that decision rests on.
///
/// Returns whether the model was **reset** — i.e. whether row positions moved. Callers holding
/// anything keyed on a row index (a shift-range anchor, a drop slot) may keep it on `false`,
/// where the same ids sit where they did; on `true` those indices name different rows now.
pub fn apply_rows_keyed<T, F>(vec_model: &VecModel<T>, new_rows: Vec<T>, id_of: F) -> bool
where
    T: Clone + PartialEq + 'static,
    F: Fn(&T) -> i32,
{
    let cur_count = vec_model.row_count();
    if cur_count == new_rows.len() {
        // One pass decides both questions: the id check needs each current row in hand
        // anyway, so comparing it in full also tells the write loop which rows to skip.
        let mut differs = Vec::with_capacity(cur_count);
        let mut all_match = true;
        for (i, new_r) in new_rows.iter().enumerate() {
            match vec_model.row_data(i) {
                Some(cur) if id_of(&cur) == id_of(new_r) => differs.push(cur != *new_r),
                _ => {
                    all_match = false;
                    break;
                }
            }
        }
        if all_match {
            for (i, new_r) in new_rows.into_iter().enumerate() {
                if differs[i] {
                    vec_model.set_row_data(i, new_r);
                }
            }
            return false;
        }
    }
    vec_model.set_vec(new_rows);
    true
}

/// Writes `rows` over `vec_model` keeping the rows equal at either end: between them each row
/// written over an old one, and only the surplus inserted or removed. A delegate keeps its place,
/// so one past rows that come or go is handed another row's data: its host moves what is open.
pub fn splice_rows<T: Clone + PartialEq + 'static>(vec_model: &VecModel<T>, rows: Vec<T>) {
    let (old_len, new_len) = (vec_model.row_count(), rows.len());
    let shorter = old_len.min(new_len);
    let same_at = |old: usize, new: usize| vec_model.row_data(old).as_ref() == Some(&rows[new]);
    let head = (0..shorter).take_while(|&i| same_at(i, i)).count();
    let tail =
        (0..shorter - head).take_while(|&i| same_at(old_len - 1 - i, new_len - 1 - i)).count();

    let overlap_end = shorter - tail;
    let mut changed = rows.into_iter().enumerate().skip(head);
    for (index, row) in changed.by_ref().take(overlap_end - head) {
        if vec_model.row_data(index).as_ref() != Some(&row) {
            vec_model.set_row_data(index, row);
        }
    }
    for (index, row) in changed.take(new_len.saturating_sub(old_len)) {
        vec_model.insert(index, row);
    }
    for _ in new_len..old_len {
        vec_model.remove(overlap_end);
    }
}

/// Swap `rows` into a `VecModel<T>`-backed model, or log under `label` and leave the model alone
/// if the downcast fails. Generic over the row type, every grid and list holding its own.
pub fn replace_rows<T: Clone + 'static>(model: &ModelRc<T>, rows: Vec<T>, label: &str) {
    let Some(vm) = util::installed::<VecModel<T>, _>(model, label) else {
        return;
    };
    vm.set_vec(rows);
}

/// Empty a `VecModel<T>`-backed model in place, logging a downcast miss under `label`, so a
/// leave's `SharedString`s drop on the tick its images are released.
pub fn clear_vec_model<T: Clone + 'static>(model: &ModelRc<T>, label: &str) {
    replace_rows(model, Vec::new(), label);
}

#[cfg(test)]
#[path = "tests/model_diff_tests.rs"]
mod tests;
