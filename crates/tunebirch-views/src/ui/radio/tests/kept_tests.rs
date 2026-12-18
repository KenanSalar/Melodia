//! The two local tabs' order and their needle.
//!
//! Both are in-memory walks over a list the user filled by hand, so nothing on screen reports a
//! mistake in either: a wrong comparator is a list in a plausible-looking order, and a field
//! missing from the haystack is a station the box can never find.

use super::*;

/// A kept station with the four fields the order and the needle read, and nothing else that
/// matters here.
fn station(name: &str, added: &str, plays: i32, last_played: Option<&str>) -> RadioStation {
    RadioStation {
        id: 1,
        station_uuid: None,
        name: name.to_owned(),
        stream_url: "https://example.test/stream".to_owned(),
        homepage: None,
        local_homepage: None,
        favicon_url: None,
        local_favicon_url: None,
        local_tags: None,
        local_country: None,
        artwork_path: None,
        tags: String::new(),
        country: String::new(),
        country_code: String::new(),
        language: String::new(),
        codec: String::new(),
        probed_codec: None,
        bitrate: 0,
        hls: false,
        is_favorite: true,
        // What `to_natural_sort_key` writes for these names, spelled out rather than derived: the
        // order under test is the column's, and re-deriving it here would hide a comparator that
        // sorted on `name` instead.
        sort_key: name.to_lowercase(),
        date_added: added.to_owned(),
        last_played: last_played.map(str::to_owned),
        play_count: plays,
    }
}

/// The names `sort_stations` leaves behind, in order.
fn ordered<'a>(stations: &'a [RadioStation], field: &str, dir: SortDir) -> Vec<&'a str> {
    let mut refs: Vec<&RadioStation> = stations.iter().collect();
    sort_stations(&mut refs, field, dir);
    refs.into_iter().map(|s| s.name.as_str()).collect()
}

/// Four stations that disagree on every axis, so no two fields can produce the same order by
/// accident. `Beta` and `Delta` share a play count, which is what the tiebreak is for.
fn sample() -> Vec<RadioStation> {
    vec![
        station("Delta", "2026-01-04T00:00:00.000+00:00", 5, Some("2026-02-01T00:00:00.000+00:00")),
        station("Alpha", "2026-01-03T00:00:00.000+00:00", 1, None),
        station(
            "Charlie",
            "2026-01-02T00:00:00.000+00:00",
            9,
            Some("2026-03-01T00:00:00.000+00:00"),
        ),
        station("Beta", "2026-01-01T00:00:00.000+00:00", 5, Some("2026-01-01T00:00:00.000+00:00")),
    ]
}

/// Each field, and each of them reversed. The default arm is name order rather than "leave it
/// alone": a `views.json` written by a build with a field this one doesn't know must land on
/// something the arrow beside it agrees with.
#[test]
fn every_sort_field_orders_by_itself_and_reverses_cleanly() {
    let stations = sample();

    assert_eq!(ordered(&stations, "name", SortDir::Asc), ["Alpha", "Beta", "Charlie", "Delta"]);
    assert_eq!(ordered(&stations, "name", SortDir::Desc), ["Delta", "Charlie", "Beta", "Alpha"]);

    assert_eq!(ordered(&stations, "added", SortDir::Asc), ["Beta", "Charlie", "Alpha", "Delta"]);
    assert_eq!(
        ordered(&stations, "added", SortDir::Desc),
        ["Delta", "Alpha", "Charlie", "Beta"],
        "most recently added first is what the descending arrow has to mean"
    );

    assert_eq!(
        ordered(&stations, "unknown-field", SortDir::Asc),
        ["Alpha", "Beta", "Charlie", "Delta"],
        "an unrecognised field falls through to name order rather than to whatever SQL returned"
    );
}

/// The tiebreak is the whole reason these compare two keys. Without it `Beta` and `Delta` — equal
/// on plays — swap places between refreshes, which reads as the list reshuffling itself.
#[test]
fn stations_level_on_a_field_break_the_tie_by_name() {
    let stations = sample();
    assert_eq!(ordered(&stations, "plays", SortDir::Asc), ["Alpha", "Beta", "Delta", "Charlie"]);
    assert_eq!(
        ordered(&stations, "plays", SortDir::Desc),
        ["Charlie", "Delta", "Beta", "Alpha"],
        "reversing has to reverse the tiebreak too, or the two orders disagree about the pair"
    );
}

/// A station never played has no stamp at all, and `None` sorts below every `Some` — so the
/// never-played end of the list gathers at one end rather than scattering through it.
#[test]
fn a_station_never_played_sorts_below_every_station_that_was() {
    let stations = sample();
    assert_eq!(
        ordered(&stations, "played", SortDir::Asc),
        ["Alpha", "Beta", "Delta", "Charlie"],
        "the unplayed station leads the ascending order"
    );
    assert_eq!(
        ordered(&stations, "played", SortDir::Desc),
        ["Charlie", "Delta", "Beta", "Alpha"],
        "and trails the descending one, which is where 'most recently played' wants it"
    );
}

/// Every field the Favorites sort picker offers has to reach an arm of its own.
///
/// The token is a bare string on both sides, an element of the mount's `fields` array against a
/// `match` arm in [`sort_stations`], so a typo or a rename on either compiles and the picker
/// quietly sorts by the default while painting the arrow beside it as though it had worked.
/// Restating the arms here would only move the guess, so each token is run through the comparator
/// and checked against the order it names.
#[test]
fn every_sort_the_picker_offers_reaches_an_arm_of_its_own() {
    const TAB_PILLS: &str =
        include_str!("../../../../../tunebirch-ui/ui/views/radio/tab-pills.slint");

    let arrays = tunebirch_testkit::sort_mount_arrays(TAB_PILLS, "Radio.sort-field");
    assert!(
        arrays.is_some(),
        "`views/radio/tab-pills.slint` must mount a sort control bound to Radio.sort-field"
    );
    // Unreachable past the assert; spelled this way because the crate denies `unwrap`, `expect`
    // and `panic!` in tests as well as in production code.
    let Some((labels, asked)) = arrays else {
        return;
    };
    let asked: Vec<&str> = asked.split(',').map(|f| f.trim().trim_matches('"')).collect();

    // **The two arrays are indexed against each other**, so a picker that grows a label without a
    // field reads `fields[i]` past the end and sorts by the empty string.
    assert_eq!(
        labels.matches("@tr(").count(),
        asked.len(),
        "the sort picker must carry one `@tr` label per field, found {asked:?}"
    );

    let stations = sample();
    let by_default = ordered(&stations, "unknown-field", SortDir::Asc);
    for field in &asked {
        let by_field = ordered(&stations, field, SortDir::Asc);
        if *field == "name" {
            assert_eq!(by_field, by_default, "`name` is the default arm and is reached by falling");
            continue;
        }
        assert_ne!(
            by_field, by_default,
            "the picker offers `{field}`, which `sort_stations` has no arm for, so it lands on \
             name order while the row paints its arrow as though it had worked"
        );
    }
}

/// A kept station carrying a directory uuid and a stored logo, which is the pair Browse falls
/// back on.
fn logo_row(id: i64, uuid: &str, artwork_path: Option<&str>) -> RadioStation {
    let mut station = station("Kept", "2026-01-01T00:00:00.000+00:00", 0, None);
    station.id = id;
    station.station_uuid = Some(uuid.to_owned());
    station.artwork_path = artwork_path.map(str::to_owned);
    station
}

/// The logo the map holds for `uuid`. Asked per field rather than by map size, the entry itself
/// standing for either answer a row can carry.
fn remembered_logo(radio_ui: &RadioUi, uuid: &str) -> Option<String> {
    radio_ui.kept_answers.lock().get(uuid)?.logo.clone()
}

/// The map is a projection of the two caches, and the heal is what breaks a copy that isn't.
///
/// A station played out of Browse is kept with no logo, found on its own site a moment later, and
/// patched into the caches by `adopt_logo_path` — so a map built before that lands describes a
/// list that has since moved, and Browse paints a monogram beside a tab drawing the real thing.
/// Only a second play fixed it, because only a second play re-read the row.
#[test]
fn a_logo_found_after_the_refresh_still_reaches_browse() {
    let radio_ui = RadioUi::new(false, None, crate::ui::fixtures::unrooted_paths());
    radio_ui.recent.lock().stations = vec![logo_row(7, "uuid-7", None)];
    remember_kept_answers(&radio_ui);
    assert!(remembered_logo(&radio_ui, "uuid-7").is_none(), "the row had no logo yet");

    adopt_logo_path(&radio_ui, 7, "/store/7.png");
    remember_kept_answers(&radio_ui);

    assert_eq!(remembered_logo(&radio_ui, "uuid-7").as_deref(), Some("/store/7.png"));
}

/// The other half, and the one the bug actually lived in: the helper was right and the heal never
/// called it.
///
/// A walk rather than a driven `heal_logos`, that one being network work behind a `JoinSet`. Both
/// write sites are asserted, since a refresh that skipped it would leave Browse a whole section
/// behind instead of one heal behind.
#[test]
fn every_write_to_the_two_caches_re_derives_the_map() {
    let source = include_str!("../kept.rs");
    for site in ["pub fn refresh", "async fn heal_logos"] {
        let body = source
            .split_once(site)
            .and_then(|(_, rest)| rest.split_once("\n}\n"))
            .map_or("", |(body, _)| body);
        assert!(
            body.contains("remember_kept_answers("),
            "`{site}` moves what a row holds, and Browse reads the map rather than the caches"
        );
    }
}

/// Both lists feed it, and a station the user typed in feeds neither: Browse asks the directory,
/// which has no name for a row that was never in it.
#[test]
fn the_map_spans_both_tabs_and_skips_what_no_directory_page_can_name() {
    let radio_ui = RadioUi::new(false, None, crate::ui::fixtures::unrooted_paths());
    radio_ui.kept.lock().stations = vec![logo_row(1, "uuid-1", Some("/store/1.png")), {
        let mut typed = logo_row(2, "uuid-2", Some("/store/2.png"));
        typed.station_uuid = None;
        typed
    }];
    radio_ui.recent.lock().stations = vec![logo_row(3, "uuid-3", Some("/store/3.png"))];

    remember_kept_answers(&radio_ui);

    let answers = radio_ui.kept_answers.lock();
    assert_eq!(answers.len(), 2);
    assert!(answers.contains_key("uuid-1"), "a favorite");
    assert!(answers.contains_key("uuid-3"), "and a station only ever played");
}

/// The format the map holds for `uuid`, [`remembered_logo`]'s twin.
fn remembered_format(radio_ui: &RadioUi, uuid: &str) -> Option<String> {
    radio_ui.kept_answers.lock().get(uuid)?.format.clone()
}

/// Browse draws what a play measured, so a station that answered a format and never a logo still
/// has something to hand over. Gated on the logo alone it would be skipped and the browse row
/// would keep stating the container.
#[test]
fn a_row_that_answers_only_a_format_still_earns_an_entry() {
    let radio_ui = RadioUi::new(false, None, crate::ui::fixtures::unrooted_paths());
    let mut measured = logo_row(1, "uuid-1", None);
    measured.probed_codec = Some("OPUS".to_owned());
    radio_ui.kept.lock().stations = vec![measured];

    remember_kept_answers(&radio_ui);

    assert_eq!(remembered_format(&radio_ui, "uuid-1").as_deref(), Some("OPUS"));
    assert!(remembered_logo(&radio_ui, "uuid-1").is_none(), "it never had a logo to remember");
}

/// The same station sits in both caches, and the two rows are read from different queries: the
/// recents projection can carry a measurement where the favorites one carries the logo. Merged per
/// entry rather than per field, whichever cache is walked last wins outright and the other answer
/// disappears from Browse.
#[test]
fn a_later_row_that_lost_one_answer_does_not_blank_the_other() {
    let radio_ui = RadioUi::new(false, None, crate::ui::fixtures::unrooted_paths());
    radio_ui.kept.lock().stations = vec![logo_row(1, "uuid-1", Some("/store/1.png"))];
    let mut only_a_format = logo_row(1, "uuid-1", None);
    only_a_format.probed_codec = Some("OPUS".to_owned());
    radio_ui.recent.lock().stations = vec![only_a_format];

    remember_kept_answers(&radio_ui);

    assert_eq!(remembered_logo(&radio_ui, "uuid-1").as_deref(), Some("/store/1.png"));
    assert_eq!(remembered_format(&radio_ui, "uuid-1").as_deref(), Some("OPUS"));
}

/// A path the refresh already blanked must not come back through the map — the file is gone, and
/// a card handed a dead path drew nothing at all where a monogram was the honest answer.
#[test]
fn a_row_whose_logo_went_missing_contributes_nothing() {
    let radio_ui = RadioUi::new(false, None, crate::ui::fixtures::unrooted_paths());
    radio_ui.kept.lock().stations = vec![logo_row(1, "uuid-1", Some("/store/1.png"))];
    remember_kept_answers(&radio_ui);
    assert_eq!(remembered_logo(&radio_ui, "uuid-1").as_deref(), Some("/store/1.png"));

    radio_ui.kept.lock().stations = vec![logo_row(1, "uuid-1", None)];
    remember_kept_answers(&radio_ui);
    assert!(remembered_logo(&radio_ui, "uuid-1").is_none());
}

/// What the box can reach. The card shows name, country, codec and tags, and the needle covers
/// all four — a field drawn but not searchable is the shape of miss nobody reports, since the
/// station is visibly right there while the filter says it is not.
#[test]
fn the_needle_reaches_every_field_the_card_draws() {
    let mut station = station("Jazz FM", "2026-01-01T00:00:00.000+00:00", 0, None);
    station.tags = "smooth jazz, lounge".to_owned();
    station.country = "Germany".to_owned();
    station.codec = "MP3".to_owned();

    for needle in ["jazz", "lounge", "germany", "mp3", "FM"] {
        assert!(
            station_matches(&station, &fold_needle(needle)),
            "{needle:?} names something the card draws and must match"
        );
    }
    assert!(!station_matches(&station, &fold_needle("classical")));
    assert!(
        !station_matches(&station, &fold_needle("https")),
        "the stream URL is not on the card and must not be searchable — every station would match"
    );
}

/// The card draws what a play measured wherever it has one, so a station the directory files under
/// `OGG` reads `OGG/OPUS` and the box has to find it by either word.
///
/// Matched as the two raw columns rather than through `RadioStation::format`, which would allocate
/// a composed string per row per keystroke. The cost is the one case below: a needle spanning the
/// separator names something drawn on the card and still finds nothing.
#[test]
fn the_needle_reaches_the_format_a_play_measured() {
    let mut station = station("Jazz FM", "2026-01-01T00:00:00.000+00:00", 0, None);
    station.codec = "OGG".to_owned();
    station.probed_codec = Some("OPUS".to_owned());

    for needle in ["ogg", "opus"] {
        assert!(
            station_matches(&station, &fold_needle(needle)),
            "{needle:?} is half of what the card draws and must match"
        );
    }
    assert!(
        !station_matches(&station, &fold_needle("ogg/opus")),
        "the columns are matched apart, so a needle spanning the separator cannot land"
    );
}

/// The fold is what makes the box work on the directory's own data, which is full of accents and
/// of names the user will type in lower case.
#[test]
fn the_needle_ignores_case_and_accents() {
    let mut station = station("Radio Días", "2026-01-01T00:00:00.000+00:00", 0, None);
    station.country = "España".to_owned();

    assert!(station_matches(&station, &fold_needle("dias")));
    assert!(station_matches(&station, &fold_needle("ESPANA")));
    assert!(
        station_matches(&station, &fold_needle("")),
        "an empty needle matches everything, which is what lets the walk run unconditionally"
    );
}

/// A kept station answering to `id`, named so a failure says which station resolved.
fn numbered(id: i64, name: &str) -> RadioStation {
    let mut kept = station(name, "2026-01-01T00:00:00.000+00:00", 0, None);
    kept.id = id;
    kept
}

/// The names `resolve_keys` hands back, in the order it hands them.
fn resolved(radio_ui: &RadioUi, tab: RadioTab, ids: &[i64]) -> Vec<String> {
    resolve_keys(radio_ui, tab, ids.iter().copied()).into_iter().map(|kept| kept.name).collect()
}

/// A Copy lists a selection in the order it was picked, so the cache's own order must not leak
/// through.
#[test]
fn a_selection_resolves_in_the_order_it_was_picked() {
    let radio_ui = RadioUi::new(false, None, crate::ui::fixtures::unrooted_paths());
    radio_ui.kept.lock().stations =
        vec![numbered(1, "Alpha"), numbered(2, "Beta"), numbered(3, "Gamma")];

    assert_eq!(resolved(&radio_ui, RadioTab::Favorites, &[3, 1]), ["Gamma", "Alpha"]);
}

/// A refresh can drop a station between the menu opening and the click, and the rest of the set
/// still acts.
#[test]
fn an_id_the_tab_no_longer_lists_resolves_to_nothing() {
    let radio_ui = RadioUi::new(false, None, crate::ui::fixtures::unrooted_paths());
    radio_ui.kept.lock().stations = vec![numbered(2, "Beta")];

    assert_eq!(resolved(&radio_ui, RadioTab::Favorites, &[99, 2]), ["Beta"]);
}

#[test]
fn each_kept_tab_resolves_against_its_own_list() {
    let radio_ui = RadioUi::new(false, None, crate::ui::fixtures::unrooted_paths());
    radio_ui.kept.lock().stations = vec![numbered(1, "Favorite")];
    radio_ui.recent.lock().stations = vec![numbered(2, "Played")];

    assert_eq!(resolved(&radio_ui, RadioTab::Recent, &[1, 2]), ["Played"]);
}
