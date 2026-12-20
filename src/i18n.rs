use std::sync::OnceLock;
use windows::Win32::Globalization::GetUserDefaultUILanguage;

pub struct Strings {
    pub show_lyrics: &'static str,
    pub position: &'static str,
    pub pos_left: &'static str,
    pub pos_right: &'static str,
    pub start_with_windows: &'static str,
    pub open_spotify: &'static str,
    pub refresh_position: &'static str,
    pub exit: &'static str,
}

const TR: Strings = Strings {
    show_lyrics: "Şarkı sözlerini göster",
    position: "Konum",
    pos_left: "Sol",
    pos_right: "Sağ",
    start_with_windows: "Windows ile başlat",
    open_spotify: "Spotify'ı aç",
    refresh_position: "Konumu yenile",
    exit: "Çıkış",
};

const EN: Strings = Strings {
    show_lyrics: "Show synced lyrics",
    position: "Position",
    pos_left: "Left",
    pos_right: "Right",
    start_with_windows: "Start with Windows",
    open_spotify: "Open Spotify",
    refresh_position: "Refresh position",
    exit: "Exit",
};

pub fn strings() -> &'static Strings {
    static IS_TR: OnceLock<bool> = OnceLock::new();
    let is_tr = *IS_TR.get_or_init(|| {
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        (lang_id & 0x03FF) == 0x001F // LANG_TURKISH
    });
    if is_tr {
        &TR
    } else {
        &EN
    }
}
