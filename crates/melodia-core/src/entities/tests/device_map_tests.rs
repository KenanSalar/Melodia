use super::super::device_map::DeviceMap;

const CARD: &str = "hw:CARD=UMC22";

/// System default is a field of its own, so clearing a device's value can't take it, and the
/// reverse.
#[test]
fn system_default_and_a_device_keep_their_own_value() {
    let mut map = DeviceMap::<i32>::default();
    map.insert(None, -2);
    map.insert(Some(CARD.to_owned()), 4);

    let removed = map.remove(Some(CARD));

    assert_eq!(removed, Some(4), "the device's own value comes back");
    assert_eq!(map.for_device(Some(CARD)), None);
    assert_eq!(map.for_device(None), Some(&-2), "System default's stays");
}

fn holding(device: Option<&str>, value: i32) -> DeviceMap<i32> {
    let mut map = DeviceMap::default();
    map.insert(device.map(str::to_owned), value);
    map
}

/// A write changing one field has to reach what the device already holds: a fresh default would
/// drop every field the write didn't name.
#[test]
fn an_edit_reaches_what_the_device_already_holds() {
    let cases = [
        ("System default, held", holding(None, 4), None, 5),
        ("System default, absent", DeviceMap::default(), None, 1),
        ("a card, held", holding(Some(CARD), 4), Some(CARD), 5),
        ("a card, absent", DeviceMap::default(), Some(CARD), 1),
    ];
    for (what, mut map, device, expected) in cases {
        *map.get_or_insert_default(device.map(str::to_owned)) += 1;

        assert_eq!(map.for_device(device), Some(&expected), "{what}");
    }
}

/// One USB device as Windows lists it on two ports.
const FIRST_PORT: &str = "{0.0.0.00000000}.{first-port}";
const SECOND_PORT: &str = "{0.0.0.00000000}.{second-port}";

fn devices_holding(entries: &[(&str, i32)]) -> DeviceMap<i32> {
    let mut map = DeviceMap::default();
    for &(device, value) in entries {
        map.insert(Some(device.to_owned()), value);
    }
    map
}

/// A move takes the setting along rather than copying it, so the old port can't later hand it to
/// another device. A recognition that pairs again after a failed write moves the same entry twice.
#[test]
fn a_rekey_moves_the_entry_over_the_target_and_a_repeat_changes_nothing() {
    let cases = [
        ("the old port held, the new none", devices_holding(&[(FIRST_PORT, 4)]), (None, Some(4))),
        ("both held", devices_holding(&[(FIRST_PORT, 4), (SECOND_PORT, 7)]), (None, Some(4))),
        ("a repeat, the new port held", devices_holding(&[(SECOND_PORT, 4)]), (None, Some(4))),
        ("neither held", DeviceMap::default(), (None, None)),
    ];
    for (what, mut map, expected) in cases {
        map.rekey(FIRST_PORT, SECOND_PORT);

        let held = (map.for_device(Some(FIRST_PORT)), map.for_device(Some(SECOND_PORT)));
        assert_eq!(held, (expected.0.as_ref(), expected.1.as_ref()), "{what}");
    }
}
