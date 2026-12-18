//! Tests for the hardware key an endpoint's adapter-side connector gives. Reading the connector
//! needs a device, and is tested by hand.

use super::port_free;

/// The UMC22's key, as both its ports read it.
const UMC22_KEY: &str =
    r"usb#vid_08bb&pid_2902&mi_00#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global/00010002";

/// The pin is all that tells one adapter's endpoints apart, so it outlasts the port in the key.
#[test]
fn a_usb_endpoint_keys_by_its_hardware_and_pin_whatever_the_port() {
    let rows = [
        (
            "the first port",
            concat!(
                r"{2}.\\?\usb#vid_08bb&pid_2902&mi_00#7&1c4bf2b3&0&0000",
                r"#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global/00010002",
            ),
            UMC22_KEY,
        ),
        (
            "another port",
            concat!(
                r"{2}.\\?\usb#vid_08bb&pid_2902&mi_00#7&3a9d0e57&0&0000",
                r"#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global/00010002",
            ),
            UMC22_KEY,
        ),
        (
            "spelled in capitals",
            concat!(
                r"{2}.\\?\USB#VID_08BB&PID_2902&MI_00#7&1C4BF2B3&0&0000",
                r"#{6994AD04-93EF-11D0-A3CC-00A0C9223196}\GLOBAL/00010002",
            ),
            UMC22_KEY,
        ),
        (
            "the adapter's other pin",
            concat!(
                r"{2}.\\?\usb#vid_08bb&pid_2902&mi_00#7&1c4bf2b3&0&0000",
                r"#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global/00010001",
            ),
            r"usb#vid_08bb&pid_2902&mi_00#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global/00010001",
        ),
    ];
    for (what, connector, expected) in rows {
        let key = port_free(connector);

        assert_eq!(key.as_deref(), Some(expected), "{what}");
    }
}

/// Keyed, one Bluetooth headset's settings could pair onto another's.
#[test]
fn no_endpoint_off_usb_is_keyed() {
    let rows = [
        (
            "a Bluetooth hands-free device",
            concat!(
                r"{2}.\\?\BTHHFENUM#BthHFPAudio#8&2a3b4c5d&0&97",
                r"#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\Wave/00010001",
            ),
        ),
        (
            "a Bluetooth stereo device, named by its chip's vendor alone",
            concat!(
                r"{2}.\\?\BTHENUM#{0000110b-0000-1000-8000-00805f9b34fb}_LOCALMFG&005d",
                r"#7&1f2e3d4c&0&000000000000_C00000000",
                r"#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\Wave/00010001",
            ),
        ),
        (
            "an HD Audio codec",
            concat!(
                r"{2}.\\?\HDAUDIO#FUNC_01&VEN_10EC&DEV_0897&SUBSYS_00000000&REV_1000",
                r"#4&1a2b3c4d&0&0001",
                r"#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\singlelineouttopo/00010001",
            ),
        ),
    ];
    for (what, connector) in rows {
        let key = port_free(connector);

        assert_eq!(key, None, "{what}");
    }
}

#[test]
fn a_connector_not_shaped_as_a_device_interface_path_is_not_keyed() {
    let rows = [
        ("nothing", ""),
        (
            "no instance segment",
            concat!(
                r"{2}.\\?\usb#vid_08bb&pid_2902&mi_00",
                r"#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global/00010002",
            ),
        ),
        (
            "a segment past the interface",
            concat!(
                r"{2}.\\?\usb#vid_08bb&pid_2902&mi_00#7&1c4bf2b3&0&0000",
                r"#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global/00010002#0",
            ),
        ),
    ];
    for (what, connector) in rows {
        let key = port_free(connector);

        assert_eq!(key, None, "{what}");
    }
}
