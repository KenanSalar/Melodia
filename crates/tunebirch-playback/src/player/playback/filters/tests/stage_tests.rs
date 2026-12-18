//! The filter stage as a source plays it: a change of set crossfades rather than snapping unless
//! it only glides the equalizer's bands, the bit-identical bypass comes back once nothing is left
//! running, the level comes down by exactly the curve's loudest point, and a gain stepping ahead of
//! the filters steps their output without ringing.
//!
//! Read through `dsp_engaged`, which reports the source's bypass, one mono sample at a time. At
//! [`SWAP_RATE`] a frame is a millisecond, so a swap's ramp is [`SWAP_MS`] samples.

use std::sync::Arc;
use std::time::Duration;

use super::{FilterStage, Retune, SWAP_MS};
use crate::player::playback::crossfade::FadeShared;
use crate::player::playback::equalizer::{DspControls, EqShared, EqSource};
use crate::player::playback::filters::response::ResponseGrid;
use crate::player::playback::filters::shared::{FilterSetWriter, Levelling};
use crate::player::playback::replaygain::TrackReplayGain;
use crate::player::playback::tests::helpers::{TestSource, bits, fill_sine, nz_u32};
use tunebirch_audio::player::source::audio::AudioSource;
use tunebirch_core::entities::equalizer::TenBandCurve;
use tunebirch_core::entities::parametric::{FilterKind, FilterSet, ParametricFilter};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SWAP_RATE: u32 = 1_000;

/// Far below full scale, so the limiter never moves and only the correction shapes the output.
const QUIET: [f32; 8] = [-0.25, -0.15, -0.05, 0.05, 0.15, 0.25, 0.1, -0.1];

const BOOST: ParametricFilter =
    ParametricFilter { kind: FilterKind::Peaking, freq_hz: 100.0, gain_db: 6.0, q: 1.0 };

fn quiet(len: usize) -> Vec<f32> {
    QUIET.iter().copied().cycle().take(len).collect()
}

fn swap_frames() -> Result<usize, std::num::TryFromIntError> {
    usize::try_from(SWAP_MS)
}

fn writer_with(filter: ParametricFilter) -> Result<FilterSetWriter, Box<dyn std::error::Error>> {
    let mut writer = FilterSetWriter::default();
    writer.publish(&FilterSet::try_from(vec![filter])?, Levelling::Automatic);
    Ok(writer)
}

/// A mono source on `writer`'s set with the equalizer and `ReplayGain` off, which gate nothing of
/// the correction's.
fn corrected_source(writer: &FilterSetWriter, input: Vec<f32>, rate: u32) -> EqSource<TestSource> {
    let controls = DspControls { correction: writer.shared(), ..DspControls::default() };
    EqSource::new(
        TestSource::new(input, 1, rate),
        controls,
        TrackReplayGain::default(),
        FadeShared::idle(),
    )
}

/// Whether the source reads as processed after each of the next `samples` it plays.
fn engaged_per_sample(source: &mut EqSource<TestSource>, samples: usize) -> Vec<bool> {
    (0..samples)
        .map(|_| {
            let _ = source.next();
            source.dsp_engaged()
        })
        .collect()
}

fn pull(source: &mut EqSource<TestSource>, samples: usize) {
    for _ in 0..samples {
        let _ = source.next();
    }
}

/// The outgoing curve fades for the whole swap, and the moment it lands with nothing left to run
/// the source is a passthrough again.
#[test]
fn a_clear_fades_the_correction_out_over_the_swap_then_bypasses() -> TestResult {
    let swap = swap_frames()?;
    let mut writer = writer_with(BOOST)?;
    let mut source = corrected_source(&writer, quiet(512), SWAP_RATE);
    pull(&mut source, swap + 1);

    writer.clear();
    let engaged = engaged_per_sample(&mut source, swap + 5);

    assert_eq!(engaged, [vec![true; swap], vec![false; 5]].concat());
    Ok(())
}

/// A new track takes the correction as it stands, or every track would open on a fade into it.
#[test]
fn a_source_takes_the_set_playing_when_it_starts_with_no_ramp() -> TestResult {
    let swap = swap_frames()?;
    let mut writer = writer_with(BOOST)?;
    let mut source = corrected_source(&writer, quiet(512), SWAP_RATE);
    pull(&mut source, 1);

    writer.clear();
    let engaged = engaged_per_sample(&mut source, swap + 5);

    assert_eq!(
        engaged,
        [vec![true; swap], vec![false; 5]].concat(),
        "a clear right after the first sample has to start its swap at once"
    );
    Ok(())
}

/// Switching device twice in a row plays both swaps whole, back to back, rather than cutting the
/// first short.
#[test]
fn a_swap_arriving_mid_ramp_waits_for_the_ramp_to_land() -> TestResult {
    let swap = swap_frames()?;
    let mut writer = FilterSetWriter::default();
    let mut source = corrected_source(&writer, quiet(512), SWAP_RATE);
    pull(&mut source, 1);
    writer.publish(&FilterSet::try_from(vec![BOOST])?, Levelling::Automatic);
    let before = engaged_per_sample(&mut source, 10);

    writer.clear();
    let after = engaged_per_sample(&mut source, 2 * swap + 5 - 10);

    assert_eq!([before, after].concat(), [vec![true; 2 * swap], vec![false; 5]].concat());
    Ok(())
}

#[test]
fn a_seek_lands_a_swap_in_flight_at_its_target() -> TestResult {
    let swap = swap_frames()?;
    let input = quiet(256);
    let mut writer = writer_with(BOOST)?;
    let mut source = corrected_source(&writer, input.clone(), SWAP_RATE);
    pull(&mut source, swap + 1);
    writer.clear();
    pull(&mut source, 10);

    source.try_seek(Duration::ZERO)?;
    let after_seek: Vec<f32> = source.collect();

    assert_eq!(bits(&after_seek), bits(&input), "the cleared correction must be gone at the seek");
    Ok(())
}

#[test]
fn a_seek_starts_the_correction_from_rest() -> TestResult {
    let input = quiet(400);
    let writer = writer_with(BOOST)?;
    let fresh: Vec<f32> = corrected_source(&writer, input.clone(), SWAP_RATE).collect();
    let mut warmed = corrected_source(&writer, input, SWAP_RATE);
    pull(&mut warmed, 200);

    warmed.try_seek(Duration::ZERO)?;
    let after_seek: Vec<f32> = warmed.collect();

    assert_eq!(bits(&after_seek), bits(&fresh));
    Ok(())
}

#[test]
fn a_swap_between_two_sets_with_nothing_running_keeps_the_bypass() -> TestResult {
    let above_nyquist = ParametricFilter { freq_hz: 20_000.0, ..BOOST };
    let mut writer = writer_with(above_nyquist)?;
    let mut source = corrected_source(&writer, quiet(512), 8_000);
    pull(&mut source, 1);

    writer.clear();
    let engaged = engaged_per_sample(&mut source, 10);

    assert_eq!(engaged, vec![false; 10]);
    Ok(())
}

#[test]
fn a_correction_filter_sits_out_from_nyquist_up() -> TestResult {
    let cases =
        [("just under", 3_999.0, true), ("at", 4_000.0, false), ("just over", 4_001.0, false)];
    for (what, freq_hz, engaged) in cases {
        let writer = writer_with(ParametricFilter { freq_hz, ..BOOST })?;
        let mut source = corrected_source(&writer, quiet(64), 8_000);

        let _ = source.next();

        assert_eq!(source.dsp_engaged(), engaged, "{what} Nyquist at 8 kHz");
    }
    Ok(())
}

const TONE_RATE: u32 = 48_000;
/// [`TONE_RATE`] as the sine is drawn at it.
const TONE_RATE_HZ: f32 = 48_000.0;
const TONE_HZ: f32 = 1_000.0;

/// Far past `f32` rounding and what is left of the filters' settling, far under the factor of two
/// a missing headroom leaves.
const TONE_TOLERANCE: f32 = 1e-4;

/// A quiet tone where both curves below peak, long enough for the filters to settle.
fn tone() -> Vec<f32> {
    let mut samples = vec![0.0; 4_800];
    fill_sine(&mut samples, TONE_HZ, TONE_RATE_HZ, 0.1);
    samples
}

const PEAK_AT_TONE: ParametricFilter =
    ParametricFilter { kind: FilterKind::Peaking, freq_hz: 1_000.0, gain_db: 6.0, q: 1.41 };

/// The last 10 ms of each, once the filters have settled.
fn settled_tails<'a>(output: &'a [f32], input: &'a [f32]) -> (&'a [f32], &'a [f32]) {
    (&output[output.len() - 480..], &input[input.len() - 480..])
}

/// The level comes down by the loudest point and no further, so a tone at the peak plays at the
/// level it came in at: boosted, it would reach the limiter.
#[test]
fn a_tone_at_the_corrections_peak_plays_at_its_own_level() -> TestResult {
    let input = tone();
    let writer = writer_with(PEAK_AT_TONE)?;

    let output: Vec<f32> = corrected_source(&writer, input.clone(), TONE_RATE).collect();

    let (played, came_in) = settled_tails(&output, &input);
    assert!(
        played.iter().zip(came_in).all(|(o, i)| (o - i).abs() < TONE_TOLERANCE),
        "the 1 kHz tone left the +6 dB peak at another level"
    );
    Ok(())
}

/// A slider boosting under the correction's peak stacks on it, so its rebuild has to take the
/// band into the headroom or the tone plays twice as loud.
#[test]
fn a_slider_moved_under_a_correction_counts_in_its_headroom() -> TestResult {
    const ONE_KHZ_BAND: usize = 5;
    let input = tone();
    let writer = writer_with(PEAK_AT_TONE)?;
    let mut bands = FilterSetWriter::default();
    bands.publish(&TenBandCurve::flat().filters(), Levelling::Preamp);
    let eq = EqShared::new(true, bands.shared());
    let controls = DspControls { eq, correction: writer.shared(), ..DspControls::default() };
    let mut source = EqSource::new(
        TestSource::new(input.clone(), 1, TONE_RATE),
        controls,
        TrackReplayGain::default(),
        FadeShared::idle(),
    );
    let mut output: Vec<f32> = source.by_ref().take(2_400).collect();

    let mut boosted = TenBandCurve::flat();
    boosted.set_band(ONE_KHZ_BAND, 6.0);
    bands.publish(&boosted.filters(), Levelling::Preamp);
    output.extend(source);

    let (played, came_in) = settled_tails(&output, &input);
    assert!(
        played.iter().zip(came_in).all(|(o, i)| (o - i).abs() < TONE_TOLERANCE),
        "the 1 kHz tone left a +6 dB band over the +6 dB correction at another level"
    );
    Ok(())
}

/// A mono source on `eq` and `correction`, at the tones' rate.
fn source_on(
    eq: Arc<EqShared>,
    correction: &FilterSetWriter,
    input: Vec<f32>,
) -> EqSource<TestSource> {
    EqSource::new(
        TestSource::new(input, 1, TONE_RATE),
        DspControls { eq, correction: correction.shared(), ..DspControls::default() },
        TrackReplayGain::default(),
        FadeShared::idle(),
    )
}

/// A parametric curve's boost comes down with no correction beside it, so it can't clip.
#[test]
fn a_tone_at_a_parametric_curves_peak_plays_at_its_own_level() -> TestResult {
    let input = tone();
    let mut bands = FilterSetWriter::default();
    bands.publish(&FilterSet::try_from(vec![PEAK_AT_TONE])?, Levelling::Automatic);
    let eq = EqShared::new(true, bands.shared());

    let output: Vec<f32> = source_on(eq, &FilterSetWriter::default(), input.clone()).collect();

    let (played, came_in) = settled_tails(&output, &input);
    assert!(
        played.iter().zip(came_in).all(|(o, i)| (o - i).abs() < TONE_TOLERANCE),
        "the 1 kHz tone left the +6 dB parametric peak at another level"
    );
    Ok(())
}

const GLIDING: ParametricFilter =
    ParametricFilter { kind: FilterKind::Peaking, freq_hz: 1_000.0, gain_db: 3.0, q: 1.41 };

/// Whether a stage taking a new set on `retune` crossfades from [`GLIDING`] to `to`, both sets
/// published with `levelling`.
fn crossfades_to(
    retune: Retune,
    levelling: Levelling,
    to: Vec<ParametricFilter>,
) -> Result<bool, Box<dyn std::error::Error>> {
    let grid = ResponseGrid::new(f64::from(TONE_RATE));
    let mut writer = FilterSetWriter::default();
    let shared = writer.shared();
    let mut stage = FilterStage::new(1, nz_u32(TONE_RATE), retune);
    writer.publish(&FilterSet::try_from(vec![GLIDING])?, levelling);
    stage.poll(&shared, &grid);
    writer.publish(&FilterSet::try_from(to)?, levelling);

    stage.poll(&shared, &grid);

    Ok(stage.fading())
}

fn gliding_with(edit: impl FnOnce(&mut ParametricFilter)) -> Vec<ParametricFilter> {
    let mut filter = GLIDING;
    edit(&mut filter);
    vec![filter]
}

/// Retuned in place, any change past a drag's step clicks.
#[test]
fn only_a_glide_of_the_same_filters_retunes_in_place() -> TestResult {
    let (glide, fade) = (Retune::GlideInPlace, Retune::Crossfade);
    let preamp = Levelling::Preamp;
    let cases = [
        (
            "a gain just inside a glide",
            glide,
            preamp,
            gliding_with(|f| f.gain_db = 4.0_f64.next_down()),
            false,
        ),
        ("a gain a whole glide away", glide, preamp, gliding_with(|f| f.gain_db = 4.0), false),
        (
            "a gain just past a glide",
            glide,
            preamp,
            gliding_with(|f| f.gain_db = 4.0_f64.next_up()),
            true,
        ),
        ("a frequency moved", glide, preamp, gliding_with(|f| f.freq_hz = 1_100.0), true),
        ("a Q moved", glide, preamp, gliding_with(|f| f.q = 2.0), true),
        ("another kind", glide, preamp, gliding_with(|f| f.kind = FilterKind::LowShelf), true),
        ("a band added", glide, preamp, vec![GLIDING, GLIDING], true),
        (
            "a curve levelling itself",
            glide,
            Levelling::Automatic,
            gliding_with(|f| f.gain_db = 3.5),
            true,
        ),
        ("a mount that always crossfades", fade, preamp, gliding_with(|f| f.gain_db = 3.5), true),
    ];
    for (what, retune, levelling, to, expected) in cases {
        assert_eq!(crossfades_to(retune, levelling, to)?, expected, "{what}");
    }
    Ok(())
}

/// Where each step below lands, well inside either tone.
const STEP_AT: usize = 2_400;

/// Far over f32 rounding and [`FAR_CUT`]'s trace on a 100 Hz tone, far under the ring a step left
/// in the filters' state sets off.
const STEP_TOLERANCE: f32 = 1e-4;

/// What `source` plays, with `step` made once [`STEP_AT`] samples have played.
fn played_across(mut source: EqSource<TestSource>, step: impl FnOnce()) -> Vec<f32> {
    let mut output: Vec<f32> = source.by_ref().take(STEP_AT).collect();
    step();
    output.extend(source);
    output
}

/// Whether two outputs agree from [`STEP_AT`] on, within [`STEP_TOLERANCE`].
fn agree_after_the_step(output: &[f32], reference: &[f32]) -> bool {
    let (after, reference_after) = (&output[STEP_AT..], &reference[STEP_AT..]);
    after.len() == reference_after.len()
        && after.iter().zip(reference_after).all(|(o, r)| (o - r).abs() < STEP_TOLERANCE)
}

/// The preamp acts ahead of the bands, so their state holds the old level the moment it steps.
#[test]
fn a_preamp_step_plays_as_if_the_preamp_had_always_been_there() {
    const ONE_KHZ_BAND: usize = 5;
    const STEPPED_DB: f32 = -6.0;
    let mut boosted = TenBandCurve::flat();
    boosted.set_band(ONE_KHZ_BAND, 12.0);
    let mut bands = FilterSetWriter::default();
    bands.publish(&boosted.filters(), Levelling::Preamp);
    let always = EqShared::new(true, bands.shared());
    always.set_preamp(STEPPED_DB);
    let reference: Vec<f32> = source_on(always, &FilterSetWriter::default(), tone()).collect();
    let stepped = EqShared::new(true, bands.shared());
    let source = source_on(Arc::clone(&stepped), &FilterSetWriter::default(), tone());

    let output = played_across(source, || stepped.set_preamp(STEPPED_DB));

    assert!(agree_after_the_step(&output, &reference), "the bands rang after the preamp's step");
}

/// A tone [`SHELF`] boosts, long enough to outlast the correction's crossfade.
fn low_tone() -> Vec<f32> {
    let mut samples = vec![0.0; 9_600];
    fill_sine(&mut samples, 100.0, TONE_RATE_HZ, 0.5);
    samples
}

/// Low and large, levelled by its plateau, so a step left in its state rings loudest.
const SHELF: ParametricFilter =
    ParametricFilter { kind: FilterKind::LowShelf, freq_hz: 105.0, gain_db: 12.0, q: 0.7 };

/// A peaking filter is unity at DC, so this leaves the shelf's plateau the curve's loudest point;
/// narrow and near Nyquist, it all but leaves a 100 Hz tone alone.
const FAR_CUT: ParametricFilter =
    ParametricFilter { kind: FilterKind::Peaking, freq_hz: 20_000.0, gain_db: -1.0, q: 10.0 };

/// The level moves from after the bands to the correction ahead of them, so their state holds the
/// signal at its old level the moment the correction comes in.
#[test]
fn a_correction_coming_in_under_a_levelling_curve_rings_nothing_through_it() -> TestResult {
    let mut bands = FilterSetWriter::default();
    bands.publish(&FilterSet::try_from(vec![SHELF])?, Levelling::Automatic);
    let eq = || EqShared::new(true, bands.shared());
    let reference: Vec<f32> = source_on(eq(), &FilterSetWriter::default(), low_tone()).collect();
    let mut correction = FilterSetWriter::default();
    let source = source_on(eq(), &correction, low_tone());
    let far_cut = FilterSet::try_from(vec![FAR_CUT])?;

    let output = played_across(source, || correction.publish(&far_cut, Levelling::Automatic));

    assert!(agree_after_the_step(&output, &reference), "the bands rang as the level handed over");
    Ok(())
}
