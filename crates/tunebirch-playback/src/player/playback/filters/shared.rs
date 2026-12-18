//! The set every source plays, written by one [`FilterSetWriter`] and read lock-free on the audio
//! thread under a sequence count. A set spans many cells, so a reader landing mid-write would
//! otherwise build a curve that is half one set and half another.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering, fence};

use crate::player::playback::dsp::AtomicF64;
use tunebirch_core::entities::parametric::{
    FilterKind, FilterSet, MAX_PARAMETRIC_FILTERS, ParametricFilter,
};

/// Whether a set brings the level down by its own loudest boost, or leaves that to the preamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Levelling {
    Automatic,
    Preamp,
}

/// An even sequence is a settled set and an odd one a write under way.
pub struct FilterSetShared {
    sequence: AtomicU64,
    len: AtomicUsize,
    /// Written under the sequence with the cells, so a set is never read with another's.
    automatic: AtomicBool,
    cells: [FilterCell; MAX_PARAMETRIC_FILTERS],
}

impl FilterSetShared {
    /// Whether the count moved past `last`, a hint only: [`Self::read_if_changed`] reads the set.
    pub(crate) fn moved_since(&self, last: Option<u64>) -> bool {
        Some(self.sequence.load(Ordering::Relaxed)) != last
    }

    /// A set newer than `last`, or `None` while a write is under way, which the caller retries at
    /// its next frame rather than spinning on the audio thread.
    pub(crate) fn read_if_changed(&self, last: Option<u64>) -> Option<(u64, PublishedSet)> {
        let before = self.sequence.load(Ordering::Acquire);
        if Some(before) == last || !before.is_multiple_of(2) {
            return None;
        }
        let len = self.len.load(Ordering::Relaxed);
        let levelling = if self.automatic.load(Ordering::Relaxed) {
            Levelling::Automatic
        } else {
            Levelling::Preamp
        };
        let filters = self.cells.each_ref().map(FilterCell::load);
        // Holds the cell loads above the recheck, so a write that overlapped them moves the count.
        fence(Ordering::Acquire);
        let after = self.sequence.load(Ordering::Relaxed);
        (after == before).then_some((before, PublishedSet { filters, len, levelling }))
    }
}

/// The only handle that changes the set. It isn't `Clone` and writes through `&mut self`, since
/// two writers interleaving could each leave the count even mid-write.
pub struct FilterSetWriter {
    shared: Arc<FilterSetShared>,
}

/// Starts empty, every source playing it flat until the first publish.
impl Default for FilterSetWriter {
    fn default() -> Self {
        let shared = FilterSetShared {
            sequence: AtomicU64::new(0),
            len: AtomicUsize::new(0),
            automatic: AtomicBool::new(false),
            cells: std::array::from_fn(|_| FilterCell::new()),
        };
        Self { shared: Arc::new(shared) }
    }
}

impl FilterSetWriter {
    pub fn shared(&self) -> Arc<FilterSetShared> {
        Arc::clone(&self.shared)
    }

    pub fn publish(&mut self, filters: &FilterSet, levelling: Levelling) {
        self.write(filters.filters(), levelling);
    }

    /// Every source fades to flat. An empty set has no boost to level.
    pub fn clear(&mut self) {
        self.write(&[], Levelling::Preamp);
    }

    fn write(&mut self, filters: &[ParametricFilter], levelling: Levelling) {
        let shared = &*self.shared;
        let settled = shared.sequence.load(Ordering::Relaxed);
        shared.sequence.store(settled + 1, Ordering::Relaxed);
        // A reader that sees any cell written below sees the count gone odd as well.
        fence(Ordering::Release);
        for (cell, filter) in shared.cells.iter().zip(filters) {
            cell.store(filter);
        }
        shared.len.store(filters.len(), Ordering::Relaxed);
        shared.automatic.store(levelling == Levelling::Automatic, Ordering::Relaxed);
        shared.sequence.store(settled + 2, Ordering::Release);
    }
}

/// A settled copy of the set, on the reader's stack.
pub(crate) struct PublishedSet {
    filters: [ParametricFilter; MAX_PARAMETRIC_FILTERS],
    len: usize,
    levelling: Levelling,
}

impl PublishedSet {
    pub(crate) fn filters(&self) -> &[ParametricFilter] {
        &self.filters[..self.len]
    }

    pub(crate) fn levelling(&self) -> Levelling {
        self.levelling
    }
}

struct FilterCell {
    kind: AtomicU8,
    freq_hz: AtomicF64,
    gain_db: AtomicF64,
    q: AtomicF64,
}

impl FilterCell {
    fn new() -> Self {
        Self {
            kind: AtomicU8::new(0),
            freq_hz: AtomicF64::new(0.0),
            gain_db: AtomicF64::new(0.0),
            q: AtomicF64::new(0.0),
        }
    }

    fn store(&self, filter: &ParametricFilter) {
        self.kind.store(kind_to_cell(filter.kind), Ordering::Relaxed);
        self.freq_hz.store(filter.freq_hz);
        self.gain_db.store(filter.gain_db);
        self.q.store(filter.q);
    }

    fn load(&self) -> ParametricFilter {
        ParametricFilter {
            kind: kind_from_cell(self.kind.load(Ordering::Relaxed)),
            freq_hz: self.freq_hz.load(),
            gain_db: self.gain_db.load(),
            q: self.q.load(),
        }
    }
}

fn kind_to_cell(kind: FilterKind) -> u8 {
    match kind {
        FilterKind::Peaking => 0,
        FilterKind::LowShelf => 1,
        FilterKind::HighShelf => 2,
    }
}

/// Only [`kind_to_cell`]'s codes are ever stored, so the fallback is a cell never written.
fn kind_from_cell(code: u8) -> FilterKind {
    match code {
        1 => FilterKind::LowShelf,
        2 => FilterKind::HighShelf,
        _ => FilterKind::Peaking,
    }
}

#[cfg(test)]
#[path = "tests/shared_tests.rs"]
mod tests;
