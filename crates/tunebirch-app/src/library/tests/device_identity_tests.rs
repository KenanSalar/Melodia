//! The pairing that recognizes a device listed under a new id, and the collision that keeps a move
//! from overwriting. Recording, and the move across every map, need an `AppState`.

use super::{Adoption, held_by_both, pairs};
use crate::services::settings::{DeviceRecord, DeviceRecords};
use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_playback::player::playback::output::OutputDevice;

/// The UMC22's key, the same on every port and for every UMC22.
const UMC22: &str =
    r"usb#vid_08bb&pid_2902&mi_00#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global/00010002";
const ANOTHER_MODEL: &str =
    r"usb#vid_05ac&pid_110a&mi_00#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global/00010001";

/// The ids Windows gives a USB device with no serial number on each port.
const PORT_1: &str = "{0.0.0.00000000}.{port-1}";
const PORT_2: &str = "{0.0.0.00000000}.{port-2}";
const PORT_3: &str = "{0.0.0.00000000}.{port-3}";
const PORT_4: &str = "{0.0.0.00000000}.{port-4}";

fn recorded(entries: &[(&str, &str)]) -> DeviceRecords {
    entries
        .iter()
        .map(|&(id, hardware)| (id.to_owned(), DeviceRecord { hardware: hardware.to_owned() }))
        .collect()
}

fn listed(id: &str, hardware: Option<&str>) -> OutputDevice {
    OutputDevice {
        id: id.to_owned(),
        name: "USB Audio CODEC".to_owned(),
        hardware: hardware.map(str::to_owned),
    }
}

/// Each pair as `(from, to)`, sorted, since the order pairs come in decides nothing.
fn paired(records: &DeviceRecords, listed: &[OutputDevice]) -> Vec<(String, String)> {
    let mut pairs: Vec<_> =
        pairs(records, listed).into_iter().map(|Adoption { from, to }| (from, to)).collect();
    pairs.sort();
    pairs
}

fn moves(entries: &[(&str, &str)]) -> Vec<(String, String)> {
    entries.iter().map(|&(from, to)| (from.to_owned(), to.to_owned())).collect()
}

/// A wrong pair hands one device's correction to another, and identical devices share a key, so a
/// move is made only where the key names one device gone and one come.
#[test]
fn a_recorded_device_pairs_only_where_its_hardware_leaves_no_choice() {
    let cases = [
        (
            "moved to another port",
            recorded(&[(PORT_1, UMC22)]),
            vec![listed(PORT_2, Some(UMC22))],
            moves(&[(PORT_1, PORT_2)]),
        ),
        (
            "beside another model, unrecorded",
            recorded(&[(PORT_1, UMC22)]),
            vec![listed(PORT_2, Some(UMC22)), listed(PORT_3, Some(ANOTHER_MODEL))],
            moves(&[(PORT_1, PORT_2)]),
        ),
        (
            "two models, each moved",
            recorded(&[(PORT_1, UMC22), (PORT_3, ANOTHER_MODEL)]),
            vec![listed(PORT_2, Some(UMC22)), listed(PORT_4, Some(ANOTHER_MODEL))],
            moves(&[(PORT_1, PORT_2), (PORT_3, PORT_4)]),
        ),
        (
            "listed where it was recorded",
            recorded(&[(PORT_1, UMC22)]),
            vec![listed(PORT_1, Some(UMC22))],
            moves(&[]),
        ),
        ("nothing recorded", DeviceRecords::new(), vec![listed(PORT_1, Some(UMC22))], moves(&[])),
        (
            "another model on the new port",
            recorded(&[(PORT_1, UMC22)]),
            vec![listed(PORT_2, Some(ANOTHER_MODEL))],
            moves(&[]),
        ),
        (
            "hardware that can't be read",
            recorded(&[(PORT_1, UMC22)]),
            vec![listed(PORT_2, None)],
            moves(&[]),
        ),
        (
            "twins plugged in together",
            recorded(&[(PORT_1, UMC22)]),
            vec![listed(PORT_1, Some(UMC22)), listed(PORT_2, Some(UMC22))],
            moves(&[]),
        ),
        (
            "the twin left behind, recorded beside it",
            recorded(&[(PORT_1, UMC22), (PORT_2, UMC22)]),
            vec![listed(PORT_2, Some(UMC22))],
            moves(&[]),
        ),
        (
            "two gone, one back",
            recorded(&[(PORT_1, UMC22), (PORT_2, UMC22)]),
            vec![listed(PORT_3, Some(UMC22))],
            moves(&[]),
        ),
        (
            "one gone, two come",
            recorded(&[(PORT_1, UMC22)]),
            vec![listed(PORT_2, Some(UMC22)), listed(PORT_3, Some(UMC22))],
            moves(&[]),
        ),
    ];
    for (what, records, listed, expected) in cases {
        assert_eq!(paired(&records, &listed), expected, "{what}");
    }
}

fn holding(devices: &[&str]) -> DeviceMap<i32> {
    let mut map = DeviceMap::default();
    for &device in devices {
        map.insert(Some(device.to_owned()), 0);
    }
    map
}

/// Where both ports hold a setting, each kept its own, and a move would lose one. The new port
/// holding one alone is a move a failed write left half done, which has to finish.
#[test]
fn a_move_collides_only_where_both_ports_hold_a_setting() {
    let adoption = Adoption { from: PORT_1.to_owned(), to: PORT_2.to_owned() };
    let cases = [
        ("both", holding(&[PORT_1, PORT_2]), true),
        ("the old port alone", holding(&[PORT_1]), false),
        ("the new port alone", holding(&[PORT_2]), false),
        ("neither", DeviceMap::default(), false),
    ];
    for (what, map, collides) in cases {
        assert_eq!(held_by_both(&map, &adoption), collides, "{what}");
    }
}
