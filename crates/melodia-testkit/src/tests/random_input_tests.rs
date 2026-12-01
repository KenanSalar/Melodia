use super::{SplitMix64, Sweep};

/// The expected values are what Vigna's `splitmix64.c` prints, so this holds the generator to the
/// reference rather than to itself. Zero is in the table because some generators stick there.
#[test]
fn splitmix64_draws_the_reference_sequence() {
    let table: [(u64, [u64; 5]); 2] = [
        (
            0,
            [
                0xE220_A839_7B1D_CDAF,
                0x6E78_9E6A_A1B9_65F4,
                0x06C4_5D18_8009_454F,
                0xF88B_B8A8_724C_81EC,
                0x1B39_896A_51A8_749B,
            ],
        ),
        (
            0x0123_4567_89AB_CDEF,
            [
                0x157A_3807_A48F_AA9D,
                0xD573_529B_34A1_D093,
                0x2F90_B72E_996D_CCBE,
                0xA2D4_1933_4C46_67EC,
                0x0140_4CE9_1493_8008,
            ],
        ),
    ];

    for (seed, expected) in table {
        let mut rng = SplitMix64::new(seed);
        let drawn: [u64; 5] = std::array::from_fn(|_| rng.next_u64());
        assert_eq!(drawn, expected, "seed {seed:#018X}");
    }
}

/// Draws "abc", "a" and "ab" in that order, the check failing each with its own text.
fn sweep_failing_every_draw() {
    let mut draws = ["abc", "a", "ab"].into_iter();
    let sweep = Sweep { seed: 7, cases: 3 };
    sweep.drawn(
        |_| draws.next().unwrap_or_default().to_owned(),
        |text: &String| assert!(text.is_empty(), "{text}"),
    );
}

/// The three panics differ in message, so a report grouping by message reads one bug as three.
#[test]
#[should_panic(expected = "3 of 3 cases panicked, at 1 locations (seed 0x0000000000000007)")]
fn a_sweep_fails_on_its_check_s_panics_counted_by_location_with_its_seed() {
    sweep_failing_every_draw();
}

/// The shortest is the middle draw, so a report keeping the first or the last input fails this.
#[test]
#[should_panic(expected = "shortest, draw 1:\n  \"a\"")]
fn a_location_reports_its_shortest_input_as_a_literal() {
    sweep_failing_every_draw();
}
