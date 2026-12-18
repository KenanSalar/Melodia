//! Tests for the verdict: each stage against the input that moves it, one row at a time, over a
//! path where everything else is clean.

use std::num::NonZero;

use tunebirch_audio::player::source::audio::{Shape, SourceFormat};
use tunebirch_playback::player::playback::output::claim::{Fallback, FallbackReason};
use tunebirch_playback::player::playback::output::encode::DeviceFormat;
use tunebirch_playback::player::playback::output::voice::PlayingSource;
use tunebirch_playback::player::playback::output::{DeviceLevel, Negotiated, OutputFormat};

use super::{Grade, SignalInputs, Stages, Transport, Verdict, evaluate};

/// What an MP3 or an Ogg Vorbis file decodes to.
const LOSSY: SourceFormat = SourceFormat { lossy: true, ..SourceFormat::F32 };

fn shape(channels: u16, rate: u32) -> Shape {
    Shape {
        channels: NonZero::new(channels).unwrap_or(NonZero::<u16>::MIN),
        rate: NonZero::new(rate).unwrap_or(NonZero::<u32>::MIN),
    }
}

/// A CD rip on a device at its rate, with nothing the user chose in the way.
fn clean_inputs() -> SignalInputs {
    SignalInputs {
        negotiated: Negotiated {
            device_name: Some("Test DAC".to_owned()),
            shape: shape(2, 44_100),
            format: OutputFormat::Shared(cpal::SampleFormat::F32),
            fallback: None,
            hardware_volume: false,
            device_level: None,
            offered: None,
            requested_period: None,
            period: None,
        },
        source: PlayingSource {
            shape: shape(2, 44_100),
            format: SourceFormat { bits: 16, float: false, lossy: false },
            dsp_engaged: false,
        },
        eq_on: false,
        rg_on: false,
        correction_on: false,
        crossfeed_on: false,
        transport: Transport { volume: 100, muted: false, speed: 1.0, crossfading: false },
    }
}

/// Every stage clean but the output, which shared mode always converts.
const CLEAN: Stages = Stages {
    source: Grade::Clean,
    dsp: Grade::Clean,
    speed: Grade::Clean,
    volume: Grade::Clean,
    crossfade: Grade::Clean,
    rate: Grade::Clean,
    channels: Grade::Clean,
    output: Grade::Converted,
};

/// Shared output is out of sight, so no amount of care upstream of it earns the claim.
#[test]
fn shared_output_never_reads_bit_perfect() {
    let path = evaluate(clean_inputs());

    assert_eq!(path.stages, CLEAN);
    assert_eq!(path.verdict, Verdict::Converted);
}

/// What a row names, the one input it moves, and the stages that should come out.
type Case = (&'static str, fn(&mut SignalInputs), Stages);

/// One input moved per row, each on or either side of the boundary the chain's own short circuits
/// draw, so a row failing names the stage whose rule moved.
#[test]
fn each_stage_grades_the_input_that_moves_it() {
    let cases: [Case; 19] = [
        ("24-bit integer fits f32", |i| i.source.format.bits = 24, CLEAN),
        (
            "a lossy decode is a reconstruction",
            |i| i.source.format = LOSSY,
            Stages { source: Grade::Converted, ..CLEAN },
        ),
        (
            "32-bit integer loses its low bits",
            |i| i.source.format.bits = 32,
            Stages { source: Grade::Converted, ..CLEAN },
        ),
        ("32-bit float fits", |i| i.source.format = SourceFormat::F32, CLEAN),
        (
            "64-bit float is narrowed",
            |i| i.source.format = SourceFormat { bits: 64, float: true, lossy: false },
            Stages { source: Grade::Converted, ..CLEAN },
        ),
        (
            "engaged DSP is the user's",
            |i| i.source.dsp_engaged = true,
            Stages { dsp: Grade::Enhanced, ..CLEAN },
        ),
        ("an EQ that is on with nothing to do", |i| i.eq_on = true, CLEAN),
        (
            "any speed but exactly one",
            |i| i.transport.speed = 1.000_001,
            Stages { speed: Grade::Enhanced, ..CLEAN },
        ),
        (
            "one step under full volume",
            |i| i.transport.volume = 99,
            Stages { volume: Grade::Enhanced, ..CLEAN },
        ),
        (
            "muted at full volume",
            |i| i.transport.muted = true,
            Stages { volume: Grade::Enhanced, ..CLEAN },
        ),
        (
            "a crossfade in flight",
            |i| i.transport.crossfading = true,
            Stages { crossfade: Grade::Enhanced, ..CLEAN },
        ),
        (
            "a device at another rate",
            |i| i.negotiated.shape = shape(2, 48_000),
            Stages { rate: Grade::Converted, ..CLEAN },
        ),
        (
            "a file at another rate",
            |i| i.source.shape = shape(2, 96_000),
            Stages { rate: Grade::Converted, ..CLEAN },
        ),
        ("mono duplicated onto stereo", |i| i.source.shape = shape(1, 44_100), CLEAN),
        ("stereo onto a wider device", |i| i.negotiated.shape = shape(6, 44_100), CLEAN),
        (
            "surround onto stereo drops channels",
            |i| i.source.shape = shape(6, 44_100),
            Stages { channels: Grade::Converted, ..CLEAN },
        ),
        (
            "stereo onto a mono device is a mean",
            |i| i.negotiated.shape = shape(1, 44_100),
            Stages { channels: Grade::Converted, ..CLEAN },
        ),
        (
            "three channels onto stereo, one past the device",
            |i| i.source.shape = shape(3, 44_100),
            Stages { channels: Grade::Converted, ..CLEAN },
        ),
        ("an equally wide device", |i| i.negotiated.shape = shape(2, 44_100), CLEAN),
    ];

    for (what, change, expected) in cases {
        let mut inputs = clean_inputs();
        change(&mut inputs);
        assert_eq!(evaluate(inputs).stages, expected, "{what}");
    }
}

/// On the device's own control the volume changes no sample, so any audible level grades clean.
/// The silence at zero and a mute are still the voices', and still the user's choice.
#[test]
fn a_volume_on_the_device_grades_clean_except_its_silence() {
    let cases = [
        ("full volume", 100, false, Grade::Clean),
        ("one step under full", 99, false, Grade::Clean),
        ("the quietest step", 1, false, Grade::Clean),
        ("zero is a silence in the voices", 0, false, Grade::Enhanced),
        ("muted at a level", 60, true, Grade::Enhanced),
    ];
    for (what, volume, muted, expected) in cases {
        let mut inputs = clean_inputs();
        inputs.negotiated.hardware_volume = true;
        inputs.transport.volume = volume;
        inputs.transport.muted = muted;

        let stages = evaluate(inputs).stages;

        assert_eq!(stages.volume, expected, "{what}");
    }
}

/// Where the system left the device's own control changes no sample: the device receives them
/// untouched and then plays them quieter or not at all. The row names it, and the grade stays out
/// of it, as it does for a level Tunebirch set there.
#[test]
fn the_level_the_system_left_on_the_device_grades_nothing() {
    let levels = [
        ("attenuated", DeviceLevel::new(0.2, false)),
        ("muted", DeviceLevel::new(1.0, true)),
        ("at its floor", DeviceLevel::new(0.0, false)),
    ];
    for (what, level) in levels {
        let mut inputs = exclusive_inputs();
        inputs.negotiated.device_level = Some(level);

        let path = evaluate(inputs);

        assert_eq!(path.stages.volume, Grade::Clean, "{what}");
        assert_eq!(path.verdict, Verdict::BitPerfect, "{what}");
    }
}

/// [`clean_inputs`] on an exclusive claim in the source's own 16-bit format.
fn exclusive_inputs() -> SignalInputs {
    let mut inputs = clean_inputs();
    inputs.negotiated.format = OutputFormat::Exclusive(DeviceFormat::S16);
    inputs
}

/// What a row names, the one input it moves, and the headline that should come out.
type VerdictCase = (&'static str, fn(&mut SignalInputs), Verdict);

/// The headline over an exclusive claim, which is the only output that can earn the claim at all.
#[test]
fn an_exclusive_claim_reads_the_worst_stage_and_a_fallback_reads_first() {
    let cases: [VerdictCase; 6] = [
        ("nothing in the way", |_| {}, Verdict::BitPerfect),
        ("only the user's choice", |i| i.transport.volume = 99, Verdict::Enhanced),
        ("a device at another rate", |i| i.negotiated.shape = shape(2, 48_000), Verdict::Converted),
        ("a format too narrow for the source", |i| i.source.format.bits = 24, Verdict::Converted),
        (
            "refused, with nothing else in the way",
            |i| {
                i.negotiated.format = OutputFormat::Shared(cpal::SampleFormat::F32);
                i.negotiated.fallback =
                    Some(Fallback { reason: FallbackReason::Busy, device: None });
            },
            Verdict::Fallback,
        ),
        (
            "refused, over the user's own choice",
            |i| {
                i.negotiated.fallback =
                    Some(Fallback { reason: FallbackReason::RateRefused, device: None });
                i.transport.volume = 99;
            },
            Verdict::Fallback,
        ),
    ];

    for (what, change, expected) in cases {
        let mut inputs = exclusive_inputs();
        change(&mut inputs);
        assert_eq!(evaluate(inputs).verdict, expected, "{what}");
    }
}

/// No setting puts a lossy file right, so that is the headline over whatever the later stages did,
/// and only a refused claim, which the user asked for and didn't get, reads ahead of it.
#[test]
fn a_lossy_source_reads_lossy_over_every_stage_but_a_fallback() {
    let cases: [VerdictCase; 5] = [
        (
            "on a claim that carries it whole",
            |i| i.negotiated.format = OutputFormat::Exclusive(DeviceFormat::F32),
            Verdict::Lossy,
        ),
        ("narrowed to the claim's 16 bits", |_| {}, Verdict::Lossy),
        ("at another device rate", |i| i.negotiated.shape = shape(2, 48_000), Verdict::Lossy),
        ("under the user's own choice", |i| i.transport.volume = 99, Verdict::Lossy),
        (
            "refused, and played shared",
            |i| {
                i.negotiated.format = OutputFormat::Shared(cpal::SampleFormat::F32);
                i.negotiated.fallback =
                    Some(Fallback { reason: FallbackReason::FormatRefused, device: None });
            },
            Verdict::Fallback,
        ),
    ];

    for (what, change, expected) in cases {
        let mut inputs = exclusive_inputs();
        inputs.source.format = LOSSY;
        change(&mut inputs);
        assert_eq!(evaluate(inputs).verdict, expected, "{what}");
    }
}
