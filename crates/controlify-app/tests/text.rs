use controlify_app::text::{Lang, Text, fill, system_lang, text};

/// No wildcard: a new `Text` variant does not compile until it is listed
/// here, and the test then fails until it is also in `Text::ALL`.
fn position(t: Text) -> usize {
    match t {
        Text::ThisDevice => 0,
        Text::ReceiveRequests => 1,
        Text::ReceiveOffHint => 2,
        Text::ReceiveOnHint => 3,
        Text::NearbyDevices => 4,
        Text::Scanning => 5,
        Text::NoDevices => 6,
        Text::NoDevicesHint => 7,
        Text::ConnectByAddress => 8,
        Text::ConnectByAddressHint => 9,
        Text::NoDeviceSelected => 10,
        Text::RemoteControl => 11,
        Text::FileTransfer => 12,
        Text::Connect => 13,
        Text::CopyId => 14,
        Text::CopyAddress => 15,
        Text::UpdateRequired => 16,
        Text::Busy => 17,
        Text::UnknownDevice => 18,
        Text::AllowControl => 19,
        Text::AllowFiles => 20,
        Text::AllowControlHint => 21,
        Text::VerificationCode => 22,
        Text::VerificationCodeHint => 23,
        Text::EscDeclines => 24,
        Text::DeclineHint => 25,
        Text::Decline => 26,
        Text::Allow => 27,
        Text::WaitingFor => 28,
        Text::WaitingControlHint => 29,
        Text::WaitingFilesHint => 30,
        Text::WaitingCodeHint => 31,
        Text::EscCancels => 32,
        Text::Cancel => 33,
        Text::Declined => 34,
        Text::DeclinedHint => 35,
        Text::PeerBusy => 36,
        Text::PeerBusyHint => 37,
        Text::Unreachable => 38,
        Text::UnreachableHint => 39,
        Text::NoAnswer => 40,
        Text::ConnectionLost => 41,
        Text::Ok => 42,
        Text::TryAgain => 43,
        Text::MapCmdToCtrl => 44,
        Text::ClipboardSynced => 45,
        Text::ViewOnly => 46,
        Text::EndSession => 47,
        Text::QualityAuto => 48,
        Text::QualityHigh => 49,
        Text::QualityLow => 50,
        Text::ViewOnlyByPeer => 51,
        Text::ViewOnlyWayland => 52,
        Text::WaylandKeyboard => 53,
        Text::IsControlling => 54,
        Text::IsExchangingFiles => 55,
        Text::StopInputHint => 56,
        Text::SendTo => 57,
        Text::LeftOfTotal => 58,
        Text::DropFiles => 59,
        Text::DropFilesHint => 60,
        Text::ChooseFiles => 61,
        Text::ReceivedFrom => 62,
        Text::SavedToHint => 63,
        Text::ShowInFolder => 64,
        Text::PermissionsTitle => 65,
        Text::PermissionsHint => 66,
        Text::PermissionsRelaunchHint => 67,
        Text::ScreenRecording => 68,
        Text::Accessibility => 69,
        Text::OpenSettings => 70,
        Text::Done => 71,
        Text::General => 72,
        Text::DeviceName => 73,
        Text::DeviceNameHint => 74,
        Text::Language => 75,
        Text::LanguageEnglish => 76,
        Text::LanguageTurkish => 77,
        Text::Permissions => 78,
        Text::PermissionsSettingsHint => 79,
        Text::DefaultQuality => 80,
        Text::DefaultQualityHint => 81,
        Text::Updates => 82,
        Text::CheckForUpdates => 83,
        Text::CheckForUpdatesHint => 84,
        Text::About => 85,
        Text::CheckNow => 86,
        Text::UpToDate => 87,
        Text::VersionAvailable => 88,
        Text::UpdateCheckFailed => 89,
        Text::PeerNeedsUpdate => 90,
        Text::Available => 91,
        Text::ReceiveOff => 92,
        Text::VisibleFor => 93,
        Text::AddressPlaceholder => 94,
        Text::InvalidAddress => 95,
        Text::Settings => 96,
        Text::OfflineTitle => 97,
        Text::OfflineHint => 98,
        Text::OsOther => 99,
        Text::Cut => 100,
        Text::Copy => 101,
        Text::Paste => 102,
        Text::SelectAll => 103,
        Text::ReceiveOn => 104,
        Text::KeyEsc => 105,
        Text::AllowFilesHint => 106,
        Text::NoAnswerHint => 107,
        Text::ConnectionLostHint => 108,
        Text::Display => 109,
        Text::Quality => 110,
        Text::DisplayN => 111,
        Text::UsKeyboardLayout => 112,
        Text::ViewOnlyWaylandTitle => 113,
        Text::ViewOnlyWaylandHint => 114,
        Text::ViewOnlyNoInput => 115,
    }
}

const VARIANTS: usize = 116;

#[test]
fn every_text_nonempty_in_both_langs() {
    assert_eq!(Text::ALL.len(), VARIANTS);
    for (i, &t) in Text::ALL.iter().enumerate() {
        assert_eq!(position(t), i, "Text::ALL out of order at {t:?}");
        for lang in [Lang::En, Lang::Tr] {
            assert!(!text(lang, t).trim().is_empty(), "{t:?} empty in {lang:?}");
        }
    }
}

#[test]
fn placeholders_match_between_langs() {
    let names = |s: &str| {
        let mut v: Vec<String> = s
            .split('{')
            .skip(1)
            .filter_map(|p| p.split_once('}').map(|(n, _)| n.to_owned()))
            .collect();
        v.sort();
        v
    };
    for &t in Text::ALL {
        assert_eq!(names(text(Lang::En, t)), names(text(Lang::Tr, t)), "{t:?}");
    }
}

#[test]
fn system_lang_parses_tr_tr_and_tr_and_defaults_en() {
    assert_eq!(system_lang(Some("tr-TR")), Lang::Tr);
    assert_eq!(system_lang(Some("tr_TR.UTF-8")), Lang::Tr);
    assert_eq!(system_lang(Some("tr")), Lang::Tr);
    assert_eq!(system_lang(Some("en-US")), Lang::En);
    assert_eq!(system_lang(Some("de")), Lang::En);
    assert_eq!(system_lang(Some("")), Lang::En);
    assert_eq!(system_lang(None), Lang::En);
}

#[test]
fn fill_replaces_named_placeholders() {
    assert_eq!(
        fill("{left} of {total} left", &[("total", "3"), ("left", "1")]),
        "1 of 3 left"
    );
    assert_eq!(fill("{name} and {name}", &[("name", "Mac")]), "Mac and Mac");
    assert_eq!(fill("Hi {who}", &[("name", "Mac")]), "Hi {who}");
    assert_eq!(fill("no braces", &[]), "no braces");
    assert_eq!(fill("{ x } {name", &[("name", "a")]), "{ x } {name");
    // A value is never expanded again, even when it looks like a placeholder.
    assert_eq!(
        fill(
            "{name} at {address}",
            &[("name", "{address}"), ("address", "10.0.0.2")]
        ),
        "{address} at 10.0.0.2"
    );
}
