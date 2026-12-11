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
        Text::IsControlling => 51,
        Text::IsExchangingFiles => 52,
        Text::StopInputHint => 53,
        Text::SendTo => 54,
        Text::LeftOfTotal => 55,
        Text::DropFiles => 56,
        Text::DropFilesHint => 57,
        Text::ChooseFiles => 58,
        Text::ReceivedFrom => 59,
        Text::SavedToHint => 60,
        Text::ShowInFolder => 61,
        Text::PermissionsTitle => 62,
        Text::PermissionsHint => 63,
        Text::PermissionsRelaunchHint => 64,
        Text::ScreenRecording => 65,
        Text::Accessibility => 66,
        Text::OpenSettings => 67,
        Text::Done => 68,
        Text::General => 69,
        Text::DeviceName => 70,
        Text::DeviceNameHint => 71,
        Text::Language => 72,
        Text::LanguageEnglish => 73,
        Text::LanguageTurkish => 74,
        Text::Permissions => 75,
        Text::PermissionsSettingsHint => 76,
        Text::DefaultQuality => 77,
        Text::DefaultQualityHint => 78,
        Text::Updates => 79,
        Text::CheckForUpdates => 80,
        Text::CheckForUpdatesHint => 81,
        Text::About => 82,
        Text::CheckNow => 83,
        Text::UpToDate => 84,
        Text::VersionAvailable => 85,
        Text::UpdateCheckFailed => 86,
        Text::PeerNeedsUpdate => 87,
        Text::Available => 88,
        Text::ReceiveOff => 89,
        Text::VisibleFor => 90,
        Text::AddressPlaceholder => 91,
        Text::InvalidAddress => 92,
        Text::Settings => 93,
        Text::OfflineTitle => 94,
        Text::OfflineHint => 95,
        Text::OsOther => 96,
        Text::Cut => 97,
        Text::Copy => 98,
        Text::Paste => 99,
        Text::SelectAll => 100,
        Text::ReceiveOn => 101,
        Text::KeyEsc => 102,
        Text::AllowFilesHint => 103,
        Text::NoAnswerHint => 104,
        Text::ConnectionLostHint => 105,
        Text::Display => 106,
        Text::Quality => 107,
        Text::DisplayN => 108,
        Text::UsKeyboardLayout => 109,
        Text::ViewOnlyWaylandTitle => 110,
        Text::ViewOnlyWaylandHint => 111,
        Text::ViewOnlyNoInput => 112,
        Text::ElevatedWindowsNote => 113,
        Text::WaylandViewOnlyNote => 114,
        Text::FileQueued => 115,
        Text::FileSent => 116,
        Text::FileReceived => 117,
        Text::FileCancelled => 118,
        Text::FileFailed => 119,
        Text::DoneOfTotal => 120,
        Text::PerSecond => 121,
        Text::OneFile => 122,
        Text::FileCount => 123,
        Text::FoldersNotSent => 124,
        Text::ScreenRecordingHint => 125,
        Text::AccessibilityHint => 126,
        Text::Granted => 127,
        Text::SkipForNow => 128,
        Text::Continue => 129,
        Text::OpenGuide => 130,
        Text::AppVersion => 131,
        Text::UpToDateToday => 132,
        Text::UpToDateOn => 133,
        Text::NotCheckedYet => 134,
        Text::ViewRelease => 135,
        Text::CheckTheCode => 136,
        Text::SameCodeQuestion => 137,
        Text::CodesMatch => 138,
        Text::ConnectingTo => 139,
        Text::PeerEndedSession => 140,
        Text::OneFileSavedTo => 141,
        Text::FilesSavedTo => 142,
        Text::ScreenNotShared => 143,
        Text::ScreenRecordingNeeded => 144,
        Text::CaptureFailedHint => 145,
        Text::WaitingForScreen => 146,
        Text::NoScreenTitle => 147,
        Text::NoScreenHint => 148,
    }
}

const VARIANTS: usize = 149;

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
