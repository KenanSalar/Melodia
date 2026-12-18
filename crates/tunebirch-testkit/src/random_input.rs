//! Seeded random input for the sweeps that check no input makes a parser panic.
//!
//! [`SplitMix64`] is the one generator: a published reference fixes its sequence, so a seed draws
//! the same cases on every platform, which `rand`'s `StdRng` does not promise.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;
use std::ops::Range;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

/// The seed a [`Sweep`] starts from unless it names its own.
pub const SEED: u64 = 0x1F2E_3D4C_5B6A_7988;

/// Mutated cases a sweep runs after its prefixes. Every pull request runs every sweep on two
/// platforms, so this trades how deep a sweep reaches against the suite's wall time.
pub const CASES: usize = 2_000;

/// The `max_bytes` for a parser whose caller reads input of any size, as a file the user picks. No
/// cap in production to match, so this bounds only how far a stack of mutations may grow a case.
pub const UNCAPPED: u64 = 1024 * 1024;

/// Numbers a parser reads into a fixed-width or float field: the edges, `u32`, `i64` and `u64` at
/// their largest (it parses, then overflows a sum) and one past, and spellings of no real number.
pub const ABSURD_NUMBERS: &[&str] = &[
    "-1",
    "0",
    "4294967295",
    "4294967296",
    "9223372036854775807",
    "9223372036854775808",
    "18446744073709551615",
    "18446744073709551616",
    "NaN",
    "inf",
    "-inf",
    "1e309",
];

/// Characters that break a length, line or terminator assumption: `İ` grows when lowercased,
/// U+0301 joins the character before it, U+1F3B5 takes four bytes, and a BOM hides a leading tag.
pub const HOSTILE_CHARS: &[&str] =
    &["İ", "\0", "\r", "\u{FEFF}", "\u{301}", "\u{1F3B5}", "\u{FFFD}"];

/// Bytes no UTF-8 decoder accepts: a lone continuation byte, a lead byte with nothing after it
/// (Windows-1252's `é`), an encoded surrogate, and a byte UTF-8 never uses.
pub const HOSTILE_BYTES: &[&[u8]] = &[b"\x80", b"\xE9", b"\xED\xA0\x80", b"\xFF"];

/// The edges of a binary size or count field at each width one comes in: zero, one and the
/// largest signed value in either byte order, and all ones, which is also a signed `-1`.
pub const ABSURD_FIELDS: &[&[u8]] = &[
    b"\x00",
    b"\x01",
    b"\x7F",
    b"\xFF",
    b"\x00\x00",
    b"\x00\x01",
    b"\x01\x00",
    b"\x7F\xFF",
    b"\xFF\x7F",
    b"\xFF\xFF",
    b"\x00\x00\x00\x00",
    b"\x00\x00\x00\x01",
    b"\x01\x00\x00\x00",
    b"\x7F\xFF\xFF\xFF",
    b"\xFF\xFF\xFF\x7F",
    b"\xFF\xFF\xFF\xFF",
    b"\x00\x00\x00\x00\x00\x00\x00\x00",
    b"\x00\x00\x00\x00\x00\x00\x00\x01",
    b"\x01\x00\x00\x00\x00\x00\x00\x00",
    b"\x7F\xFF\xFF\xFF\xFF\xFF\xFF\xFF",
    b"\xFF\xFF\xFF\xFF\xFF\xFF\xFF\x7F",
    b"\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF",
];

/// How many mutations stack on one document, plausible first. A sweep's mutated cases split
/// evenly across these.
const STACK_DEPTHS: [usize; 5] = [1, 2, 4, 8, 16];

/// How many times a repeated token runs: from a doubled tag to a run long enough to find a
/// recursion or a quadratic scan.
const REPEAT_COUNTS: [usize; 5] = [2, 8, 64, 512, 4_096];

/// Sebastiano Vigna's generator (<https://prng.di.unimi.it/splitmix64.c>), which draws from any
/// seed, zero included.
#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A draw from `0..bound`, which must not be empty. The remainder's bias is far below what a
    /// sweep could notice.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the remainder is below `bound`, so it fits the `usize` that came in"
    )]
    pub fn below(&mut self, bound: usize) -> usize {
        (self.next_u64() % bound as u64) as usize
    }

    /// One of `items`, which must not be empty.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// A parser's table: documents it reads as valid, and its format's own tokens.
pub struct Corpus<'a, P: ?Sized> {
    /// At least one.
    pub documents: &'a [&'a P],
    /// Spliced in whole, so a mutation lands on a tag or key the parser branches on. At least one,
    /// none of them empty.
    pub tokens: &'a [&'a P],
    /// The cap the caller enforces before this parser runs: a longer case is cut back to it.
    pub max_bytes: u64,
}

impl<P: ?Sized> Corpus<'_, P> {
    /// A cap past the address space caps nothing.
    fn max_len(&self) -> usize {
        usize::try_from(self.max_bytes).unwrap_or(usize::MAX)
    }
}

impl Corpus<'_, [u8]> {
    /// One of the documents under a drawn stack of mutations, for a case [`Sweep::drawn`] builds
    /// out of several.
    pub fn draw(&self, rng: &mut SplitMix64) -> Vec<u8> {
        let stacked = *rng.pick(&STACK_DEPTHS);
        let hostile = Vec::<u8>::hostile();
        let (_, document) =
            Mutator::<Vec<u8>> { rng, corpus: self, hostile: &hostile }.case(stacked);
        document
    }
}

/// Runs a parser over generated cases and fails once, listing every location that panicked with
/// its shortest input as a literal to keep. A panic on a thread `check` spawns isn't caught.
#[derive(Debug, Clone, Copy)]
pub struct Sweep {
    pub seed: u64,
    pub cases: usize,
}

impl Default for Sweep {
    fn default() -> Self {
        Self { seed: SEED, cases: CASES }
    }
}

impl Sweep {
    /// Every `char`-boundary prefix of each document, then [`Self::cases`] mutated documents.
    pub fn text(&self, corpus: &Corpus<'_, str>, check: impl Fn(&str)) {
        self.run(generate::<String>(corpus, *self), |text: &String| check(text));
    }

    /// Every prefix of each document, then [`Self::cases`] mutated documents.
    pub fn bytes(&self, corpus: &Corpus<'_, [u8]>, check: impl Fn(&[u8])) {
        self.run(generate::<Vec<u8>>(corpus, *self), |bytes: &Vec<u8>| check(bytes));
    }

    /// [`Self::cases`] inputs from `draw`, for a case no corpus of documents describes.
    pub fn drawn<T: RustLiteral>(
        &self,
        mut draw: impl FnMut(&mut SplitMix64) -> T,
        check: impl Fn(&T),
    ) {
        let mut rng = SplitMix64::new(self.seed);
        let cases = (0..self.cases).map(|index| (Origin::Drawn { index }, draw(&mut rng)));
        self.run(cases, check);
    }

    fn run<T: RustLiteral>(&self, cases: impl Iterator<Item = (Origin, T)>, check: impl Fn(&T)) {
        install_hook();
        let mut report = Report { seed: self.seed, cases: 0, sites: BTreeMap::new() };
        for (origin, input) in cases {
            report.cases += 1;
            if let Some(caught) = catch(&check, &input) {
                report.record(caught, origin, input.rust_literal());
            }
        }
        assert!(report.sites.is_empty(), "{report}");
    }
}

/// Renders a case as Rust source, so a failing input pastes straight into the test that keeps it.
pub trait RustLiteral {
    fn rust_literal(&self) -> String;
}

impl RustLiteral for String {
    fn rust_literal(&self) -> String {
        format!("{self:?}")
    }
}

impl RustLiteral for Vec<u8> {
    fn rust_literal(&self) -> String {
        format!("b\"{}\"", self.escape_ascii())
    }
}

/// Where a case came from, printed beside its input.
#[derive(Debug, Clone, Copy)]
enum Origin {
    Prefix { document: usize, len: usize },
    Mutated { document: usize, stacked: usize },
    Drawn { index: usize },
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Prefix { document, len } => {
                write!(f, "a {len}-byte prefix of document {document}")
            }
            Self::Mutated { document, stacked } => {
                write!(f, "document {document} after {stacked} mutations")
            }
            Self::Drawn { index } => write!(f, "draw {index}"),
        }
    }
}

fn generate<'a, B: Buffer + 'a>(
    corpus: &'a Corpus<'a, B::Piece>,
    sweep: Sweep,
) -> impl Iterator<Item = (Origin, B)> + 'a {
    let mut rng = SplitMix64::new(sweep.seed);
    let hostile = B::hostile();
    let mutated = (0..sweep.cases).map(move |case| {
        let stacked = STACK_DEPTHS[case * STACK_DEPTHS.len() / sweep.cases];
        Mutator::<B> { rng: &mut rng, corpus, hostile: &hostile }.case(stacked)
    });
    prefixes(corpus).chain(mutated)
}

fn prefixes<'a, B: Buffer + 'a>(
    corpus: &'a Corpus<'a, B::Piece>,
) -> impl Iterator<Item = (Origin, B)> + 'a {
    corpus.documents.iter().enumerate().flat_map(move |(document, &text)| {
        let whole: B = text.to_owned();
        let longest = whole.bytes().len().min(corpus.max_len());
        let ends: Vec<usize> = (0..=longest).filter(|&end| whole.is_boundary(end)).collect();
        ends.into_iter()
            .map(move |len| (Origin::Prefix { document, len }, whole.piece(0..len).to_owned()))
    })
}

/// A document under edit, so one set of mutations serves text and bytes. Text splices only at
/// `char` boundaries, so every case stays a valid `String`.
trait Buffer: Default {
    type Piece: ?Sized + ToOwned<Owned = Self> + AsRef<[u8]> + 'static;

    const MUTATIONS: &'static [Mutation];
    const FIELDS: &'static [&'static Self::Piece];

    fn as_piece(&self) -> &Self::Piece;
    fn is_boundary(&self, at: usize) -> bool;
    fn piece(&self, range: Range<usize>) -> &Self::Piece;
    fn splice_in(&mut self, range: Range<usize>, with: &Self::Piece);
    fn absurd_numbers() -> Vec<&'static Self::Piece>;
    fn hostile() -> Vec<&'static Self::Piece>;

    fn bytes(&self) -> &[u8] {
        self.as_piece().as_ref()
    }
}

impl Buffer for String {
    type Piece = str;

    /// A `str` holds no binary field, so text leaves the overwrite out.
    const MUTATIONS: &'static [Mutation] = &TEXT_MUTATIONS;
    const FIELDS: &'static [&'static str] = &[];

    fn as_piece(&self) -> &str {
        self
    }

    fn is_boundary(&self, at: usize) -> bool {
        self.is_char_boundary(at)
    }

    fn piece(&self, range: Range<usize>) -> &str {
        &self[range]
    }

    fn splice_in(&mut self, range: Range<usize>, with: &str) {
        self.replace_range(range, with);
    }

    fn absurd_numbers() -> Vec<&'static str> {
        ABSURD_NUMBERS.to_vec()
    }

    fn hostile() -> Vec<&'static str> {
        ABSURD_NUMBERS.iter().chain(HOSTILE_CHARS).copied().collect()
    }
}

impl Buffer for Vec<u8> {
    type Piece = [u8];

    const MUTATIONS: &'static [Mutation] = &BYTE_MUTATIONS;
    const FIELDS: &'static [&'static [u8]] = ABSURD_FIELDS;

    fn as_piece(&self) -> &[u8] {
        self
    }

    fn is_boundary(&self, at: usize) -> bool {
        at <= self.len()
    }

    fn piece(&self, range: Range<usize>) -> &[u8] {
        &self[range]
    }

    fn splice_in(&mut self, range: Range<usize>, with: &[u8]) {
        self.splice(range, with.iter().copied());
    }

    fn absurd_numbers() -> Vec<&'static [u8]> {
        ABSURD_NUMBERS.iter().map(|number| number.as_bytes()).collect()
    }

    fn hostile() -> Vec<&'static [u8]> {
        let text = String::hostile().into_iter().map(str::as_bytes);
        text.chain(HOSTILE_BYTES.iter().copied()).collect()
    }
}

#[derive(Debug, Clone, Copy)]
enum Mutation {
    Cut,
    DeleteSpan,
    DuplicateSpan,
    SwapLines,
    InsertToken,
    InsertHostile,
    /// Inserted beside other digits, a number merges into them, so only a swap puts the value
    /// itself in a field.
    ReplaceNumber,
    RepeatToken,
    /// [`Self::ReplaceNumber`] for binary input, where an inserted value shifts a fixed-width field
    /// along rather than filling it. Written beside a token, where a size sits next to its tag.
    OverwriteField,
}

const TEXT_MUTATIONS: [Mutation; 8] = [
    Mutation::Cut,
    Mutation::DeleteSpan,
    Mutation::DuplicateSpan,
    Mutation::SwapLines,
    Mutation::InsertToken,
    Mutation::InsertHostile,
    Mutation::ReplaceNumber,
    Mutation::RepeatToken,
];

const BYTE_MUTATIONS: [Mutation; 9] = [
    Mutation::Cut,
    Mutation::DeleteSpan,
    Mutation::DuplicateSpan,
    Mutation::SwapLines,
    Mutation::InsertToken,
    Mutation::InsertHostile,
    Mutation::ReplaceNumber,
    Mutation::RepeatToken,
    Mutation::OverwriteField,
];

struct Mutator<'a, B: Buffer> {
    rng: &'a mut SplitMix64,
    corpus: &'a Corpus<'a, B::Piece>,
    hostile: &'a [&'a B::Piece],
}

impl<B: Buffer> Mutator<'_, B> {
    fn case(&mut self, stacked: usize) -> (Origin, B) {
        let document = self.rng.below(self.corpus.documents.len());
        let mut text: B = self.corpus.documents[document].to_owned();
        for _ in 0..stacked {
            self.mutate(&mut text);
        }
        (Origin::Mutated { document, stacked }, text)
    }

    fn mutate(&mut self, text: &mut B) {
        match *self.rng.pick(B::MUTATIONS) {
            Mutation::Cut => {
                let end = self.boundary(text);
                cut_to(text, end);
            }
            Mutation::DeleteSpan => {
                let span = self.span(text);
                text.splice_in(span, B::default().as_piece());
            }
            Mutation::DuplicateSpan => {
                let span = self.span(text);
                let copy = text.piece(span.clone()).to_owned();
                text.splice_in(span.end..span.end, copy.as_piece());
            }
            Mutation::SwapLines => self.swap_lines(text),
            Mutation::InsertToken => {
                let token = *self.rng.pick(self.corpus.tokens);
                self.insert(text, token);
            }
            Mutation::InsertHostile => {
                let value = *self.rng.pick(self.hostile);
                self.insert(text, value);
            }
            Mutation::ReplaceNumber => self.replace_number(text),
            Mutation::RepeatToken => {
                let token = *self.rng.pick(self.corpus.tokens);
                let mut run = B::default();
                for _ in 0..*self.rng.pick(&REPEAT_COUNTS) {
                    let end = run.bytes().len();
                    run.splice_in(end..end, token);
                }
                self.insert(text, run.as_piece());
            }
            Mutation::OverwriteField => self.overwrite_field(text),
        }
        let max_len = self.corpus.max_len();
        if text.bytes().len() > max_len {
            let end = floor_boundary(text, max_len);
            cut_to(text, end);
        }
    }

    fn insert(&mut self, text: &mut B, piece: &B::Piece) {
        let at = self.boundary(text);
        text.splice_in(at..at, piece);
    }

    fn replace_number(&mut self, text: &mut B) {
        let runs = digit_runs(text.bytes());
        if runs.is_empty() {
            return;
        }
        let run = self.rng.pick(&runs).clone();
        let numbers = B::absurd_numbers();
        text.splice_in(run, *self.rng.pick(&numbers));
    }

    fn overwrite_field(&mut self, text: &mut B) {
        let field = *self.rng.pick(B::FIELDS);
        let width = field.as_ref().len();
        let token = self.rng.pick(self.corpus.tokens).as_ref();
        let at = match occurrences(text.bytes(), token).as_slice() {
            [] => self.boundary(text),
            found => {
                let start = *self.rng.pick(found);
                match start.checked_sub(width) {
                    Some(before) if self.rng.below(2) == 0 => before,
                    _ => start + token.len(),
                }
            }
        };
        let end = (at + width).min(text.bytes().len());
        text.splice_in(at..end, field);
    }

    fn swap_lines(&mut self, text: &mut B) {
        let lines = line_spans(text.bytes());
        let first = self.rng.below(lines.len());
        let second = self.rng.below(lines.len());
        if first == second {
            return;
        }
        let earlier = lines[first.min(second)].clone();
        let later = lines[first.max(second)].clone();
        let earlier_text = text.piece(earlier.clone()).to_owned();
        let later_text = text.piece(later.clone()).to_owned();
        // The later line first, so the earlier one's offsets still hold.
        text.splice_in(later, earlier_text.as_piece());
        text.splice_in(earlier, later_text.as_piece());
    }

    fn boundary(&mut self, text: &B) -> usize {
        floor_boundary(text, self.rng.below(text.bytes().len() + 1))
    }

    fn span(&mut self, text: &B) -> Range<usize> {
        let one = self.boundary(text);
        let other = self.boundary(text);
        one.min(other)..one.max(other)
    }
}

fn cut_to<B: Buffer>(text: &mut B, end: usize) {
    let len = text.bytes().len();
    text.splice_in(end..len, B::default().as_piece());
}

fn floor_boundary<B: Buffer>(text: &B, at: usize) -> usize {
    (0..=at).rev().find(|&end| text.is_boundary(end)).unwrap_or(0)
}

/// Each line's span, its `\n` left out; one span for a document with none.
fn line_spans(bytes: &[u8]) -> Vec<Range<usize>> {
    let mut start = 0;
    bytes
        .split(|&byte| byte == b'\n')
        .map(|line| {
            let span = start..start + line.len();
            start = span.end + 1;
            span
        })
        .collect()
}

fn occurrences(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    haystack
        .windows(needle.len())
        .enumerate()
        .filter_map(|(start, window)| (window == needle).then_some(start))
        .collect()
}

/// Each run of ASCII digits, which never splits a `char`.
fn digit_runs(bytes: &[u8]) -> Vec<Range<usize>> {
    let mut start = 0;
    bytes
        .chunk_by(|one, next| one.is_ascii_digit() == next.is_ascii_digit())
        .filter_map(|chunk| {
            let span = start..start + chunk.len();
            start = span.end;
            chunk.first().is_some_and(u8::is_ascii_digit).then_some(span)
        })
        .collect()
}

static HOOK: Once = Once::new();

thread_local! {
    /// Set while this thread runs a case, so the hook records the panic instead of printing it.
    static CATCHING: Cell<bool> = const { Cell::new(false) };
    static CAUGHT: Cell<Option<Caught>> = const { Cell::new(None) };
}

/// Chains rather than replaces, so a panic outside a case still reaches the hook before it.
fn install_hook() {
    HOOK.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if CATCHING.get() {
                CAUGHT.set(Some(Caught {
                    location: info.location().map_or_else(String::new, ToString::to_string),
                    message: info.payload_as_str().unwrap_or_default().to_owned(),
                }));
            } else {
                previous(info);
            }
        }));
    });
}

struct Caught {
    location: String,
    message: String,
}

fn catch<T>(check: &impl Fn(&T), input: &T) -> Option<Caught> {
    CATCHING.set(true);
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| check(input)));
    CATCHING.set(false);
    if outcome.is_ok() {
        return None;
    }
    // Empty only when a hook set after this one doesn't chain to it.
    Some(CAUGHT.take().unwrap_or(Caught { location: String::new(), message: String::new() }))
}

struct Report {
    seed: u64,
    cases: usize,
    sites: BTreeMap<String, Site>,
}

/// The panics raised at one location, shown by the input whose literal is shortest to paste.
struct Site {
    hits: usize,
    message: String,
    origin: Origin,
    literal: String,
}

impl Report {
    fn record(&mut self, caught: Caught, origin: Origin, literal: String) {
        let found = Site { hits: 1, message: caught.message, origin, literal };
        match self.sites.entry(caught.location) {
            Entry::Vacant(slot) => {
                slot.insert(found);
            }
            Entry::Occupied(mut slot) => {
                let kept = slot.get_mut();
                let hits = kept.hits + 1;
                if found.literal.len() < kept.literal.len() {
                    *kept = found;
                }
                kept.hits = hits;
            }
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hits: usize = self.sites.values().map(|site| site.hits).sum();
        writeln!(
            f,
            "{hits} of {} cases panicked, at {} locations (seed {:#018X})",
            self.cases,
            self.sites.len(),
            self.seed,
        )?;
        for (location, site) in &self.sites {
            writeln!(f, "\n{location}, {} cases\n  {}", site.hits, site.message)?;
            writeln!(f, "  shortest, {}:\n  {}", site.origin, site.literal)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/random_input_tests.rs"]
mod tests;
