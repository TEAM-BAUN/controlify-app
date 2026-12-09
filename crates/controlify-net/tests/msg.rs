use controlify_net::msg::{
    Codec, Mode, MonitorInfo, MouseButton, Msg, Quality, RejectReason, Stream, ViewOnlyReason,
};

fn all_variants() -> Vec<Msg> {
    vec![
        Msg::Request {
            mode: Mode::RemoteControl,
            device_name: "Studio Mac".into(),
            os: "macos".into(),
        },
        Msg::Answer {
            accepted: false,
            reason: Some(RejectReason::Busy),
            os: "windows".into(),
        },
        Msg::MouseMove {
            monitor: 1,
            x: 0.25,
            y: 0.75,
        },
        Msg::MouseButton {
            button: MouseButton::Middle,
            down: true,
        },
        Msg::Scroll { dx: -1.5, dy: 3.0 },
        Msg::Key {
            hid_usage: 0x04,
            down: false,
        },
        Msg::Clipboard {
            text: "merhaba".into(),
        },
        Msg::Monitors(vec![MonitorInfo {
            id: 0,
            name: "Built-in".into(),
            width: 3024,
            height: 1964,
            primary: true,
        }]),
        Msg::SelectMonitor { id: 2 },
        Msg::Frame {
            monitor: 0,
            codec: Codec::Jpeg,
            width: 1920,
            height: 1080,
            data: vec![0xff, 0xd8, 0x00, 0xff, 0xd9],
        },
        Msg::FileOffer {
            id: 7,
            name: "report.pdf".into(),
            size: 1 << 33,
        },
        Msg::FileData {
            id: 7,
            bytes: vec![1, 2, 3],
        },
        Msg::FileEnd { id: 7 },
        Msg::FileCancel { id: 7 },
        Msg::Bye,
        Msg::Ping,
        Msg::ViewOnly {
            reason: Some(ViewOnlyReason::User),
        },
        Msg::Quality(Quality::Low),
    ]
}

#[test]
fn roundtrip_all_variants() {
    for m in all_variants() {
        assert_eq!(Msg::decode(&m.encode()), Ok(m.clone()), "variant {m:?}");
    }
}

#[test]
fn stream_mapping() {
    for m in all_variants() {
        let expected = match m {
            Msg::Clipboard { .. } => Stream::Clipboard,
            Msg::Frame { .. } => Stream::Frame,
            Msg::FileOffer { .. }
            | Msg::FileData { .. }
            | Msg::FileEnd { .. }
            | Msg::FileCancel { .. } => Stream::File,
            _ => Stream::Control,
        };
        assert_eq!(m.stream(), expected, "variant {m:?}");
    }
}

#[test]
fn decode_garbage_is_err() {
    assert!(Msg::decode(&[0xff; 7]).is_err());
}

#[test]
fn view_only_and_quality_are_control() {
    let msgs = [
        Msg::ViewOnly {
            reason: Some(ViewOnlyReason::Unsupported),
        },
        Msg::Quality(Quality::High),
    ];
    for m in msgs {
        assert_eq!(m.stream(), Stream::Control, "variant {m:?}");
    }
}
