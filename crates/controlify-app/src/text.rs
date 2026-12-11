//! UI strings in English and Turkish. Every visible string goes through
//! [`text`] or [`t`]; templates with `{name}`-style placeholders go through
//! [`fill`].

use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    En,
    Tr,
}

/// `tr`, `tr-TR`, `tr_TR.UTF-8` give Turkish; anything else English.
pub fn system_lang(locale: Option<&str>) -> Lang {
    match locale {
        Some(l) if l.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("tr")) => Lang::Tr,
        _ => Lang::En,
    }
}

/// One variant per UI string. Placeholders are noted where present.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Text {
    ThisDevice,
    ReceiveRequests,
    ReceiveOffHint,
    ReceiveOnHint,
    NearbyDevices,
    Scanning,
    NoDevices,
    NoDevicesHint,
    ConnectByAddress,
    ConnectByAddressHint,
    NoDeviceSelected,
    RemoteControl,
    FileTransfer,
    Connect,
    CopyId,
    CopyAddress,
    UpdateRequired,
    Busy,
    UnknownDevice,
    /// `{name}`
    AllowControl,
    /// `{name}`
    AllowFiles,
    AllowControlHint,
    VerificationCode,
    /// `{name}`
    VerificationCodeHint,
    EscDeclines,
    DeclineHint,
    Decline,
    Allow,
    /// `{name}`
    WaitingFor,
    /// `{name}`
    WaitingControlHint,
    /// `{name}`
    WaitingFilesHint,
    WaitingCodeHint,
    EscCancels,
    Cancel,
    /// `{name}`
    Declined,
    DeclinedHint,
    /// `{name}`
    PeerBusy,
    PeerBusyHint,
    /// `{address}`
    Unreachable,
    UnreachableHint,
    /// `{name}`
    NoAnswer,
    /// `{name}`
    ConnectionLost,
    Ok,
    TryAgain,
    MapCmdToCtrl,
    ClipboardSynced,
    ViewOnly,
    EndSession,
    QualityAuto,
    QualityHigh,
    QualityLow,
    IsControlling,
    IsExchangingFiles,
    StopInputHint,
    /// `{name}`
    SendTo,
    /// `{left}`, `{total}`
    LeftOfTotal,
    DropFiles,
    DropFilesHint,
    ChooseFiles,
    /// `{name}`
    ReceivedFrom,
    /// `{path}`
    SavedToHint,
    ShowInFolder,
    PermissionsTitle,
    PermissionsHint,
    PermissionsRelaunchHint,
    ScreenRecording,
    Accessibility,
    OpenSettings,
    Done,
    General,
    DeviceName,
    DeviceNameHint,
    Language,
    LanguageEnglish,
    LanguageTurkish,
    Permissions,
    PermissionsSettingsHint,
    DefaultQuality,
    DefaultQualityHint,
    Updates,
    CheckForUpdates,
    CheckForUpdatesHint,
    About,
    CheckNow,
    UpToDate,
    /// `{version}`
    VersionAvailable,
    UpdateCheckFailed,
    /// `{name}`
    PeerNeedsUpdate,
    Available,
    ReceiveOff,
    /// `{time}`
    VisibleFor,
    AddressPlaceholder,
    InvalidAddress,
    Settings,
    OfflineTitle,
    OfflineHint,
    OsOther,
    Cut,
    Copy,
    Paste,
    SelectAll,
    ReceiveOn,
    /// The Escape key's label in key hints.
    KeyEsc,
    AllowFilesHint,
    NoAnswerHint,
    ConnectionLostHint,
    Display,
    Quality,
    /// `{n}`
    DisplayN,
    UsKeyboardLayout,
    /// `{name}`
    ViewOnlyWaylandTitle,
    ViewOnlyWaylandHint,
    /// `{name}`
    ViewOnlyNoInput,
    ElevatedWindowsNote,
    WaylandViewOnlyNote,
    FileQueued,
    FileSent,
    FileReceived,
    FileCancelled,
    FileFailed,
    /// `{done}`, `{total}`
    DoneOfTotal,
    /// `{rate}`
    PerSecond,
    OneFile,
    /// `{n}`
    FileCount,
    FoldersNotSent,
    ScreenRecordingHint,
    AccessibilityHint,
    Granted,
    SkipForNow,
    Continue,
    OpenGuide,
    /// `{version}`
    AppVersion,
    /// `{time}`
    UpToDateToday,
    /// `{date}`
    UpToDateOn,
    NotCheckedYet,
    ViewRelease,
    CheckTheCode,
    /// `{name}`
    SameCodeQuestion,
    CodesMatch,
    /// `{name}`
    ConnectingTo,
    /// `{name}`
    PeerEndedSession,
    /// `{path}`
    OneFileSavedTo,
    /// `{n}`, `{path}`
    FilesSavedTo,
    ScreenNotShared,
    ScreenRecordingNeeded,
    CaptureFailedHint,
    WaitingForScreen,
    /// `{name}`
    NoScreenTitle,
    NoScreenHint,
}

impl Text {
    pub const ALL: &[Text] = &[
        Text::ThisDevice,
        Text::ReceiveRequests,
        Text::ReceiveOffHint,
        Text::ReceiveOnHint,
        Text::NearbyDevices,
        Text::Scanning,
        Text::NoDevices,
        Text::NoDevicesHint,
        Text::ConnectByAddress,
        Text::ConnectByAddressHint,
        Text::NoDeviceSelected,
        Text::RemoteControl,
        Text::FileTransfer,
        Text::Connect,
        Text::CopyId,
        Text::CopyAddress,
        Text::UpdateRequired,
        Text::Busy,
        Text::UnknownDevice,
        Text::AllowControl,
        Text::AllowFiles,
        Text::AllowControlHint,
        Text::VerificationCode,
        Text::VerificationCodeHint,
        Text::EscDeclines,
        Text::DeclineHint,
        Text::Decline,
        Text::Allow,
        Text::WaitingFor,
        Text::WaitingControlHint,
        Text::WaitingFilesHint,
        Text::WaitingCodeHint,
        Text::EscCancels,
        Text::Cancel,
        Text::Declined,
        Text::DeclinedHint,
        Text::PeerBusy,
        Text::PeerBusyHint,
        Text::Unreachable,
        Text::UnreachableHint,
        Text::NoAnswer,
        Text::ConnectionLost,
        Text::Ok,
        Text::TryAgain,
        Text::MapCmdToCtrl,
        Text::ClipboardSynced,
        Text::ViewOnly,
        Text::EndSession,
        Text::QualityAuto,
        Text::QualityHigh,
        Text::QualityLow,
        Text::IsControlling,
        Text::IsExchangingFiles,
        Text::StopInputHint,
        Text::SendTo,
        Text::LeftOfTotal,
        Text::DropFiles,
        Text::DropFilesHint,
        Text::ChooseFiles,
        Text::ReceivedFrom,
        Text::SavedToHint,
        Text::ShowInFolder,
        Text::PermissionsTitle,
        Text::PermissionsHint,
        Text::PermissionsRelaunchHint,
        Text::ScreenRecording,
        Text::Accessibility,
        Text::OpenSettings,
        Text::Done,
        Text::General,
        Text::DeviceName,
        Text::DeviceNameHint,
        Text::Language,
        Text::LanguageEnglish,
        Text::LanguageTurkish,
        Text::Permissions,
        Text::PermissionsSettingsHint,
        Text::DefaultQuality,
        Text::DefaultQualityHint,
        Text::Updates,
        Text::CheckForUpdates,
        Text::CheckForUpdatesHint,
        Text::About,
        Text::CheckNow,
        Text::UpToDate,
        Text::VersionAvailable,
        Text::UpdateCheckFailed,
        Text::PeerNeedsUpdate,
        Text::Available,
        Text::ReceiveOff,
        Text::VisibleFor,
        Text::AddressPlaceholder,
        Text::InvalidAddress,
        Text::Settings,
        Text::OfflineTitle,
        Text::OfflineHint,
        Text::OsOther,
        Text::Cut,
        Text::Copy,
        Text::Paste,
        Text::SelectAll,
        Text::ReceiveOn,
        Text::KeyEsc,
        Text::AllowFilesHint,
        Text::NoAnswerHint,
        Text::ConnectionLostHint,
        Text::Display,
        Text::Quality,
        Text::DisplayN,
        Text::UsKeyboardLayout,
        Text::ViewOnlyWaylandTitle,
        Text::ViewOnlyWaylandHint,
        Text::ViewOnlyNoInput,
        Text::ElevatedWindowsNote,
        Text::WaylandViewOnlyNote,
        Text::FileQueued,
        Text::FileSent,
        Text::FileReceived,
        Text::FileCancelled,
        Text::FileFailed,
        Text::DoneOfTotal,
        Text::PerSecond,
        Text::OneFile,
        Text::FileCount,
        Text::FoldersNotSent,
        Text::ScreenRecordingHint,
        Text::AccessibilityHint,
        Text::Granted,
        Text::SkipForNow,
        Text::Continue,
        Text::OpenGuide,
        Text::AppVersion,
        Text::UpToDateToday,
        Text::UpToDateOn,
        Text::NotCheckedYet,
        Text::ViewRelease,
        Text::CheckTheCode,
        Text::SameCodeQuestion,
        Text::CodesMatch,
        Text::ConnectingTo,
        Text::PeerEndedSession,
        Text::OneFileSavedTo,
        Text::FilesSavedTo,
        Text::ScreenNotShared,
        Text::ScreenRecordingNeeded,
        Text::CaptureFailedHint,
        Text::WaitingForScreen,
        Text::NoScreenTitle,
        Text::NoScreenHint,
    ];
}

fn en(t: Text) -> &'static str {
    match t {
        Text::ThisDevice => "This device",
        Text::ReceiveRequests => "Receive requests",
        Text::ReceiveOffHint => {
            "Other computers can't see or send requests to this one. You can still connect to them."
        }
        Text::ReceiveOnHint => {
            "Computers on this network can find this one and send requests. Turns off after 10 minutes or when a session ends."
        }
        Text::NearbyDevices => "Nearby devices",
        Text::Scanning => "Scanning",
        Text::NoDevices => "No devices on this network",
        Text::NoDevicesHint => {
            "On the other computer, open Controlify and turn on Receive requests. On a VPN, connect by address below."
        }
        Text::ConnectByAddress => "Connect by address",
        Text::ConnectByAddressHint => {
            "For VPNs and other subnets. Port is optional (default 54546). Typing an address replaces the list selection."
        }
        Text::NoDeviceSelected => "No device selected",
        Text::RemoteControl => "Remote control",
        Text::FileTransfer => "File transfer",
        Text::Connect => "Connect",
        Text::CopyId => "Copy ID",
        Text::CopyAddress => "Copy address",
        Text::UpdateRequired => "Update required",
        Text::Busy => "Busy",
        Text::UnknownDevice => "Unknown device",
        Text::AllowControl => "Allow {name} to control this computer?",
        Text::AllowFiles => "Allow {name} to exchange files with this computer?",
        Text::AllowControlHint => {
            "They will see your screen and control your mouse and keyboard until you end the session."
        }
        Text::VerificationCode => "Verification code",
        Text::VerificationCodeHint => {
            "Check that this code matches the one on {name}. If it doesn't, decline."
        }
        Text::EscDeclines => "declines",
        Text::DeclineHint => "Declining ignores this device for 60 seconds.",
        Text::Decline => "Decline",
        Text::Allow => "Allow",
        Text::WaitingFor => "Waiting for {name}",
        Text::WaitingControlHint => {
            "Remote control was requested. {name} has to accept it on their screen."
        }
        Text::WaitingFilesHint => {
            "File transfer was requested. {name} has to accept it on their screen."
        }
        Text::WaitingCodeHint => {
            "Ask them to check this code. It must match the one on their screen."
        }
        Text::EscCancels => "cancels",
        Text::Cancel => "Cancel",
        Text::Declined => "{name} declined the request",
        Text::DeclinedHint => "Nothing was shared. You can send a new request when they are ready.",
        Text::PeerBusy => "{name} is in another session",
        Text::PeerBusyHint => "Try again when their current session ends.",
        Text::Unreachable => "Couldn't reach {address}",
        Text::UnreachableHint => {
            "Check the address and that Controlify is open on that computer. On a VPN, TCP port 54546 must be allowed."
        }
        Text::NoAnswer => "{name} didn't answer",
        Text::ConnectionLost => "Connection to {name} was lost",
        Text::Ok => "OK",
        Text::TryAgain => "Try again",
        Text::MapCmdToCtrl => "Map ⌘ to Ctrl",
        Text::ClipboardSynced => "Clipboard synced",
        Text::ViewOnly => "View only",
        Text::EndSession => "End session",
        Text::QualityAuto => "Auto",
        Text::QualityHigh => "High",
        Text::QualityLow => "Low",
        Text::IsControlling => "Is controlling this computer",
        Text::IsExchangingFiles => "Is exchanging files with this computer",
        Text::StopInputHint => "Stop their mouse and keyboard. They can still see your screen.",
        Text::SendTo => "Send to {name}",
        Text::LeftOfTotal => "{left} of {total} left",
        Text::DropFiles => "Drop files here to send",
        Text::DropFilesHint => "Any type, any size. Several files at once.",
        Text::ChooseFiles => "Choose files…",
        Text::ReceivedFrom => "Received from {name}",
        Text::SavedToHint => {
            "Saved to {path}. If a name is taken, a number is added (report-1.pdf)."
        }
        Text::ShowInFolder => "Show in folder",
        Text::PermissionsTitle => "Let Controlify share and control this Mac",
        Text::PermissionsHint => {
            "macOS needs two permissions on the computer that will be controlled. You can skip this if you only control other computers."
        }
        Text::PermissionsRelaunchHint => {
            "After you turn on Screen Recording, macOS may ask you to quit and reopen Controlify. This list updates by itself."
        }
        Text::ScreenRecording => "Screen Recording",
        Text::Accessibility => "Accessibility",
        Text::OpenSettings => "Open System Settings",
        Text::Done => "Done",
        Text::General => "General",
        Text::DeviceName => "Device name",
        Text::DeviceNameHint => "Shown to other computers on the network.",
        Text::Language => "Language",
        Text::LanguageEnglish => "English",
        Text::LanguageTurkish => "Türkçe",
        Text::Permissions => "Permissions",
        Text::PermissionsSettingsHint => "Screen Recording and Accessibility. macOS only.",
        Text::DefaultQuality => "Default image quality",
        Text::DefaultQualityHint => {
            "Auto lowers quality on slow networks. You can change it during a session."
        }
        Text::Updates => "Updates",
        Text::CheckForUpdates => "Check for updates",
        Text::CheckForUpdatesHint => {
            "Asks GitHub Releases for a new version. Nothing else leaves your network."
        }
        Text::About => "About",
        Text::CheckNow => "Check now",
        Text::UpToDate => "Up to date",
        Text::VersionAvailable => "Version {version} available",
        Text::UpdateCheckFailed => "Couldn't check for updates",
        Text::PeerNeedsUpdate => {
            "{name} runs a different Controlify version. Both computers need the same version."
        }
        Text::Available => "Available",
        Text::ReceiveOff => "Off",
        Text::VisibleFor => "Visible for {time}",
        Text::AddressPlaceholder => "IP address or host:port",
        Text::InvalidAddress => {
            "Enter an IP address or host name, with an optional port from 1 to 65535."
        }
        Text::Settings => "Settings",
        Text::OfflineTitle => "Networking didn't start",
        Text::OfflineHint => {
            "This computer can't receive requests or connect. Restart Controlify to try again."
        }
        Text::OsOther => "Other",
        Text::Cut => "Cut",
        Text::Copy => "Copy",
        Text::Paste => "Paste",
        Text::SelectAll => "Select All",
        Text::ReceiveOn => "On",
        Text::KeyEsc => "Esc",
        Text::AllowFilesHint => {
            "They will be able to send files to this computer and receive the files you send until you end the session."
        }
        Text::NoAnswerHint => {
            "Nothing was shared. The request expired after a minute without an answer."
        }
        Text::ConnectionLostHint => {
            "Nothing was shared. The connection dropped before the request was answered."
        }
        Text::Display => "Display",
        Text::Quality => "Quality",
        Text::DisplayN => "Display {n}",
        Text::UsKeyboardLayout => {
            "Keys are sent as typed on a US keyboard, so some letters on other layouts may not arrive."
        }
        Text::ViewOnlyWaylandTitle => "View only: {name} uses Wayland",
        Text::ViewOnlyWaylandHint => {
            "Wayland does not let other apps send mouse or keyboard input. You can watch the screen and sync the clipboard."
        }
        Text::ViewOnlyNoInput => {
            "{name} cannot accept mouse or keyboard input. You can watch the screen and sync the clipboard."
        }
        Text::ElevatedWindowsNote => "Input can't reach windows running as administrator.",
        Text::WaylandViewOnlyNote => "Wayland: they can see your screen but can't control it.",
        Text::FileQueued => "Queued",
        Text::FileSent => "Sent",
        Text::FileReceived => "Received",
        Text::FileCancelled => "Cancelled",
        Text::FileFailed => "Failed",
        Text::DoneOfTotal => "{done} of {total}",
        Text::PerSecond => "{rate}/s",
        Text::OneFile => "1 file",
        Text::FileCount => "{n} files",
        Text::FoldersNotSent => "Folders can't be sent. Drop the files inside instead.",
        Text::ScreenRecordingHint => "Lets the other computer see this screen.",
        Text::AccessibilityHint => "Lets the other computer use your mouse and keyboard.",
        Text::Granted => "Granted",
        Text::SkipForNow => "Skip for now",
        Text::Continue => "Continue",
        Text::OpenGuide => "Open guide…",
        Text::AppVersion => "Controlify {version}",
        Text::UpToDateToday => "Up to date · last checked today at {time}",
        Text::UpToDateOn => "Up to date · last checked {date}",
        Text::NotCheckedYet => "Not checked yet",
        Text::ViewRelease => "View release",
        Text::CheckTheCode => "Check the code",
        Text::SameCodeQuestion => "Does {name} show the same code?",
        Text::CodesMatch => "Codes match",
        Text::ConnectingTo => "Connecting to {name}…",
        Text::PeerEndedSession => "{name} ended the session",
        Text::OneFileSavedTo => "1 file saved to {path}",
        Text::FilesSavedTo => "{n} files saved to {path}",
        Text::ScreenNotShared => "Your screen isn't being shared",
        Text::ScreenRecordingNeeded => {
            "Allow Controlify under System Settings > Privacy & Security > Screen Recording, then start a new session."
        }
        Text::CaptureFailedHint => {
            "The screen could not be captured. End the session and try again."
        }
        Text::WaitingForScreen => "Waiting for the screen…",
        Text::NoScreenTitle => "No screen from {name} yet",
        Text::NoScreenHint => {
            "The other computer may need to allow screen recording for Controlify (on a Mac: System Settings > Privacy & Security > Screen Recording)."
        }
    }
}

fn tr(t: Text) -> &'static str {
    match t {
        Text::ThisDevice => "Bu cihaz",
        Text::ReceiveRequests => "İstekleri al",
        Text::ReceiveOffHint => {
            "Diğer bilgisayarlar bu bilgisayarı göremez ve istek gönderemez. Siz yine de onlara bağlanabilirsiniz."
        }
        Text::ReceiveOnHint => {
            "Bu ağdaki bilgisayarlar bu bilgisayarı bulup istek gönderebilir. 10 dakika sonra veya bir oturum bitince kapanır."
        }
        Text::NearbyDevices => "Yakındaki cihazlar",
        Text::Scanning => "Taranıyor",
        Text::NoDevices => "Bu ağda cihaz yok",
        Text::NoDevicesHint => {
            "Diğer bilgisayarda Controlify'ı açın ve İstekleri al seçeneğini açın. VPN kullanıyorsanız aşağıdan adresle bağlanın."
        }
        Text::ConnectByAddress => "Adresle bağlan",
        Text::ConnectByAddressHint => {
            "VPN'ler ve diğer alt ağlar için. Port isteğe bağlıdır (varsayılan 54546). Adres yazmak listedeki seçimin yerini alır."
        }
        Text::NoDeviceSelected => "Cihaz seçilmedi",
        Text::RemoteControl => "Uzaktan kontrol",
        Text::FileTransfer => "Dosya aktarımı",
        Text::Connect => "Bağlan",
        Text::CopyId => "Kimliği kopyala",
        Text::CopyAddress => "Adresi kopyala",
        Text::UpdateRequired => "Güncelleme gerekli",
        Text::Busy => "Meşgul",
        Text::UnknownDevice => "Bilinmeyen cihaz",
        Text::AllowControl => "{name} bu bilgisayarı kontrol etsin mi?",
        Text::AllowFiles => "{name} bu bilgisayarla dosya alışverişi yapsın mı?",
        Text::AllowControlHint => {
            "Siz oturumu bitirene kadar ekranınızı görür, farenizi ve klavyenizi kontrol eder."
        }
        Text::VerificationCode => "Doğrulama kodu",
        Text::VerificationCodeHint => {
            "Bu kodun {name} üzerindekiyle aynı olduğunu kontrol edin. Aynı değilse reddedin."
        }
        Text::EscDeclines => "reddeder",
        Text::DeclineHint => "Reddetmek bu cihazı 60 saniye boyunca yok sayar.",
        Text::Decline => "Reddet",
        Text::Allow => "İzin ver",
        Text::WaitingFor => "{name} bekleniyor",
        Text::WaitingControlHint => {
            "Uzaktan kontrol istendi. {name} isteği kendi ekranında kabul etmeli."
        }
        Text::WaitingFilesHint => {
            "Dosya aktarımı istendi. {name} isteği kendi ekranında kabul etmeli."
        }
        Text::WaitingCodeHint => {
            "Bu kodu kontrol etmelerini isteyin. Kendi ekranlarındakiyle aynı olmalı."
        }
        Text::EscCancels => "iptal eder",
        Text::Cancel => "İptal",
        Text::Declined => "{name} isteği reddetti",
        Text::DeclinedHint => {
            "Hiçbir şey paylaşılmadı. Hazır olduklarında yeni bir istek gönderebilirsiniz."
        }
        Text::PeerBusy => "{name} başka bir oturumda",
        Text::PeerBusyHint => "Mevcut oturumları bitince tekrar deneyin.",
        Text::Unreachable => "{address} adresine ulaşılamadı",
        Text::UnreachableHint => {
            "Adresi ve o bilgisayarda Controlify'ın açık olduğunu kontrol edin. VPN'de TCP 54546 portuna izin verilmelidir."
        }
        Text::NoAnswer => "{name} yanıt vermedi",
        Text::ConnectionLost => "{name} ile bağlantı koptu",
        Text::Ok => "Tamam",
        Text::TryAgain => "Tekrar dene",
        Text::MapCmdToCtrl => "⌘ tuşunu Ctrl yap",
        Text::ClipboardSynced => "Pano eşitlendi",
        Text::ViewOnly => "Yalnız izleme",
        Text::EndSession => "Oturumu bitir",
        Text::QualityAuto => "Otomatik",
        Text::QualityHigh => "Yüksek",
        Text::QualityLow => "Düşük",
        Text::IsControlling => "Bu bilgisayarı kontrol ediyor",
        Text::IsExchangingFiles => "Bu bilgisayarla dosya alışverişi yapıyor",
        Text::StopInputHint => {
            "Farelerini ve klavyelerini durdurun. Ekranınızı görmeye devam ederler."
        }
        Text::SendTo => "{name} cihazına gönder",
        Text::LeftOfTotal => "{total} içinden {left} kaldı",
        Text::DropFiles => "Göndermek için dosyaları buraya bırakın",
        Text::DropFilesHint => "Her tür, her boyut. Aynı anda birden çok dosya.",
        Text::ChooseFiles => "Dosya seç…",
        Text::ReceivedFrom => "{name} cihazından alınanlar",
        Text::SavedToHint => {
            "{path} klasörüne kaydedilir. Ad kullanılıyorsa sonuna numara eklenir (report-1.pdf)."
        }
        Text::ShowInFolder => "Klasörde göster",
        Text::PermissionsTitle => "Controlify bu Mac'i paylaşabilsin ve kontrol edebilsin",
        Text::PermissionsHint => {
            "macOS, kontrol edilecek bilgisayarda iki izin ister. Yalnız başka bilgisayarları kontrol edecekseniz bunu atlayabilirsiniz."
        }
        Text::PermissionsRelaunchHint => {
            "Ekran Kaydı'nı açtıktan sonra macOS, Controlify'dan çıkıp yeniden açmanızı isteyebilir. Bu liste kendiliğinden güncellenir."
        }
        Text::ScreenRecording => "Ekran Kaydı",
        Text::Accessibility => "Erişilebilirlik",
        Text::OpenSettings => "Sistem Ayarları'nı Aç",
        Text::Done => "Bitti",
        Text::General => "Genel",
        Text::DeviceName => "Cihaz adı",
        Text::DeviceNameHint => "Ağdaki diğer bilgisayarlara gösterilir.",
        Text::Language => "Dil",
        Text::LanguageEnglish => "English",
        Text::LanguageTurkish => "Türkçe",
        Text::Permissions => "İzinler",
        Text::PermissionsSettingsHint => "Ekran Kaydı ve Erişilebilirlik. Yalnız macOS.",
        Text::DefaultQuality => "Varsayılan görüntü kalitesi",
        Text::DefaultQualityHint => {
            "Otomatik, yavaş ağlarda kaliteyi düşürür. Oturum sırasında değiştirebilirsiniz."
        }
        Text::Updates => "Güncellemeler",
        Text::CheckForUpdates => "Güncellemeleri denetle",
        Text::CheckForUpdatesHint => {
            "Yeni sürümü GitHub Releases'a sorar. Ağınızdan başka hiçbir şey çıkmaz."
        }
        Text::About => "Hakkında",
        Text::CheckNow => "Şimdi denetle",
        Text::UpToDate => "Güncel",
        Text::VersionAvailable => "{version} sürümü mevcut",
        Text::UpdateCheckFailed => "Güncellemeler denetlenemedi",
        Text::PeerNeedsUpdate => {
            "{name} farklı bir Controlify sürümü kullanıyor. İki bilgisayarda da aynı sürüm olmalı."
        }
        Text::Available => "Müsait",
        Text::ReceiveOff => "Kapalı",
        Text::VisibleFor => "{time} daha görünür",
        Text::AddressPlaceholder => "IP adresi veya ana makine:port",
        Text::InvalidAddress => {
            "Bir IP adresi veya ana makine adı girin. Port isteğe bağlıdır, 1 ile 65535 arasında olmalı."
        }
        Text::Settings => "Ayarlar",
        Text::OfflineTitle => "Ağ başlatılamadı",
        Text::OfflineHint => {
            "Bu bilgisayar istek alamaz ve bağlanamaz. Yeniden denemek için Controlify'ı yeniden başlatın."
        }
        Text::OsOther => "Diğer",
        Text::Cut => "Kes",
        Text::Copy => "Kopyala",
        Text::Paste => "Yapıştır",
        Text::SelectAll => "Tümünü Seç",
        Text::ReceiveOn => "Açık",
        Text::KeyEsc => "Esc",
        Text::AllowFilesHint => {
            "Oturumu bitirene kadar bu bilgisayara dosya gönderebilecek ve sizin gönderdiğiniz dosyaları alabilecekler."
        }
        Text::NoAnswerHint => {
            "Hiçbir şey paylaşılmadı. İstek bir dakika yanıtsız kaldığı için sona erdi."
        }
        Text::ConnectionLostHint => "Hiçbir şey paylaşılmadı. Bağlantı, istek yanıtlanmadan koptu.",
        Text::Display => "Ekran",
        Text::Quality => "Kalite",
        Text::DisplayN => "Ekran {n}",
        Text::UsKeyboardLayout => {
            "Tuşlar ABD klavyesinde yazılmış gibi gönderilir, bu yüzden diğer düzenlerdeki bazı harfler ulaşmayabilir."
        }
        Text::ViewOnlyWaylandTitle => "Yalnız izleme: {name} Wayland kullanıyor",
        Text::ViewOnlyWaylandHint => {
            "Wayland, diğer uygulamaların fare veya klavye girdisi göndermesine izin vermez. Ekranı izleyebilir ve panoyu eşitleyebilirsiniz."
        }
        Text::ViewOnlyNoInput => {
            "{name} fare veya klavye girdisi kabul edemiyor. Ekranı izleyebilir ve panoyu eşitleyebilirsiniz."
        }
        Text::ElevatedWindowsNote => "Yönetici olarak çalışan pencerelere girdi ulaşamaz.",
        Text::WaylandViewOnlyNote => "Wayland: ekranınızı görebilirler ama kontrol edemezler.",
        Text::FileQueued => "Sırada",
        Text::FileSent => "Gönderildi",
        Text::FileReceived => "Alındı",
        Text::FileCancelled => "İptal edildi",
        Text::FileFailed => "Başarısız",
        Text::DoneOfTotal => "{done} / {total}",
        Text::PerSecond => "{rate}/sn",
        Text::OneFile => "1 dosya",
        Text::FileCount => "{n} dosya",
        Text::FoldersNotSent => "Klasörler gönderilemez. İçindeki dosyaları bırakın.",
        Text::ScreenRecordingHint => "Diğer bilgisayar bu ekranı görebilir.",
        Text::AccessibilityHint => "Diğer bilgisayar fare ve klavyenizi kullanabilir.",
        Text::Granted => "İzin verildi",
        Text::SkipForNow => "Şimdilik atla",
        Text::Continue => "Devam",
        Text::OpenGuide => "Rehberi aç…",
        Text::AppVersion => "Controlify {version}",
        Text::UpToDateToday => "Güncel · son denetim bugün {time}",
        Text::UpToDateOn => "Güncel · son denetim {date}",
        Text::NotCheckedYet => "Henüz denetlenmedi",
        Text::ViewRelease => "Sürümü görüntüle",
        Text::CheckTheCode => "Kodu kontrol edin",
        Text::SameCodeQuestion => "{name} aynı kodu gösteriyor mu?",
        Text::CodesMatch => "Kodlar eşleşiyor",
        Text::ConnectingTo => "{name} cihazına bağlanılıyor…",
        Text::PeerEndedSession => "{name} oturumu sonlandırdı",
        Text::OneFileSavedTo => "1 dosya şuraya kaydedildi: {path}",
        Text::FilesSavedTo => "{n} dosya şuraya kaydedildi: {path}",
        Text::ScreenNotShared => "Ekranınız paylaşılmıyor",
        Text::ScreenRecordingNeeded => {
            "Sistem Ayarları > Gizlilik ve Güvenlik > Ekran Kaydı bölümünde Controlify'a izin verin, sonra yeni bir oturum başlatın."
        }
        Text::CaptureFailedHint => "Ekran yakalanamadı. Oturumu sonlandırıp yeniden deneyin.",
        Text::WaitingForScreen => "Ekran bekleniyor…",
        Text::NoScreenTitle => "{name} ekranı henüz gelmedi",
        Text::NoScreenHint => {
            "Diğer bilgisayarın Controlify'a ekran kaydı izni vermesi gerekebilir (Mac'te: Sistem Ayarları > Gizlilik ve Güvenlik > Ekran Kaydı)."
        }
    }
}

/// Exhaustive per language: a missing translation does not compile.
pub fn text(lang: Lang, t: Text) -> &'static str {
    match lang {
        Lang::En => en(t),
        Lang::Tr => tr(t),
    }
}

/// Replaces each `{key}` with its value; unknown placeholders stay as-is.
/// One pass over the template, so a value (a peer's device name) that
/// contains `{key}` is never expanded itself.
pub fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let value = after.find('}').and_then(|close| {
            args.iter()
                .find(|(k, _)| *k == &after[..close])
                .map(|(_, v)| (close, v))
        });
        match value {
            Some((close, v)) => {
                out.push_str(v);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The UI language, set from `Config::lang` at startup and on change.
pub struct I18n(pub Lang);

impl Global for I18n {}

/// The string for `t` in the current UI language.
pub fn t(cx: &App, t: Text) -> &'static str {
    text(cx.global::<I18n>().0, t)
}
