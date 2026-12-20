use crate::settings::{self, AppLanguage};
use std::sync::atomic::{AtomicU8, Ordering};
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
    pub nav_general: &'static str,
    pub nav_media: &'static str,
    pub nav_about: &'static str,
    pub state_on: &'static str,
    pub state_off: &'static str,
    pub section_appearance: &'static str,
    pub section_behavior: &'static str,
    pub preview_label: &'static str,
    pub preview_lyrics_on: &'static str,
    pub preview_lyrics_off: &'static str,
    pub enable_filtering: &'static str,
    pub enable_filtering_desc: &'static str,
    pub filter_mode: &'static str,
    pub filter_mode_desc: &'static str,
    pub whitelist_label: &'static str,
    pub blacklist_label: &'static str,
    pub allowed_apps_title: &'static str,
    pub allowed_apps_desc: &'static str,
    pub blocked_apps_title: &'static str,
    pub blocked_apps_desc: &'static str,
    pub active_app_picker_hint: &'static str,
    pub no_active_sessions: &'static str,
    pub list_empty_hint: &'static str,
    pub add_manually_label: &'static str,
    pub placeholder_spotify: &'static str,
    pub placeholder_chrome: &'static str,
    pub remove_btn: &'static str,
    pub toast_refreshed: &'static str,
    pub toast_app_added: &'static str,
    pub toast_app_removed: &'static str,
    pub about_subtitle: &'static str,
    pub about_status_title: &'static str,
    pub about_theme: &'static str,
    pub about_theme_dark: &'static str,
    pub about_theme_light: &'static str,
    pub about_active_filter: &'static str,
    pub about_engine: &'static str,
    pub about_engine_val: &'static str,
    pub about_active_track: &'static str,
    pub about_idle: &'static str,
    pub lyrics_desc: &'static str,
    pub position_desc: &'static str,
    pub startup_desc: &'static str,
    pub language: &'static str,
    pub language_desc: &'static str,
    pub lang_auto: &'static str,
    pub add_btn: &'static str,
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
    nav_general: "Genel",
    nav_media: "Medya Kaynakları",
    nav_about: "Hakkında",
    state_on: "Açık",
    state_off: "Kapalı",
    section_appearance: "Görünüm ve Konum",
    section_behavior: "Sistem",
    preview_label: "Canlı Önizleme",
    preview_lyrics_on: "Sözler açık",
    preview_lyrics_off: "Kompakt",
    enable_filtering: "Filtrelemeyi Etkinleştir",
    enable_filtering_desc: "Hangi uygulamaların medya gösterebileceğini kontrol et",
    filter_mode: "Filtreleme Modu",
    filter_mode_desc: "Listelenen uygulamaların izinli mi engelli mi olacağını seç",
    whitelist_label: "İzin Listesi",
    blacklist_label: "Engelleme Listesi",
    allowed_apps_title: "İzin Verilen Uygulamalar",
    allowed_apps_desc: "Burada uygulama listelenmişse yalnızca onların medyası gösterilir.",
    blocked_apps_title: "Hariç Tutulan Uygulamalar",
    blocked_apps_desc: "Listelenen uygulamaların medya göstermesini engeller.",
    active_app_picker_hint: "Eklemek için aktif bir medya uygulaması seçin",
    no_active_sessions: "Aktif medya oturumu bulunamadı",
    list_empty_hint: "Liste boş — yukarıdan aktif uygulama seçin veya aşağıdan yazın",
    add_manually_label: "Uygulamanı bulamadın mı? Aşağıya yaz:",
    placeholder_spotify: "ör. Spotify.exe",
    placeholder_chrome: "ör. Chrome.exe",
    remove_btn: "Kaldır",
    toast_refreshed: "Görev çubuğu konumu yenilendi",
    toast_app_added: "Uygulama listeye eklendi",
    toast_app_removed: "Uygulama listeden kaldırıldı",
    about_subtitle: "Windows 11 görev çubuğu için hafif yerel medya ve şarkı sözü aracı",
    about_status_title: "Sistem ve Durum",
    about_theme: "Tema ve Vurgu",
    about_theme_dark: "Koyu",
    about_theme_light: "Açık",
    about_active_filter: "Aktif Filtre",
    about_engine: "Görüntü Motoru",
    about_engine_val: "Yerel Rust · Direct2D · DWM Mica Alt",
    about_active_track: "Çalan Parça",
    about_idle: "Aktif medya yok",
    lyrics_desc: "Görev çubuğunda ve açılır menüde canlı sözler",
    position_desc: "Görev çubuğunda sol veya sağ hizalama",
    startup_desc: "Windows açıldığında otomatik çalışsın",
    language: "Dil",
    language_desc: "Arayüz dili",
    lang_auto: "Otomatik",
    add_btn: "Ekle",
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
    nav_general: "General",
    nav_media: "Media Sources",
    nav_about: "About",
    state_on: "On",
    state_off: "Off",
    section_appearance: "Appearance & Position",
    section_behavior: "System",
    preview_label: "Live Preview",
    preview_lyrics_on: "Lyrics on",
    preview_lyrics_off: "Compact",
    enable_filtering: "Enable Filtering",
    enable_filtering_desc: "Control which applications can display media",
    filter_mode: "Filtering Mode",
    filter_mode_desc: "Choose whether listed apps are allowed or blocked",
    whitelist_label: "Allow List",
    blacklist_label: "Block List",
    allowed_apps_title: "Allowed Apps",
    allowed_apps_desc: "If any applications are listed here, only their media will be shown.",
    blocked_apps_title: "Excluded Apps",
    blocked_apps_desc: "Excludes an application from being displayed.",
    active_app_picker_hint: "Select a currently playing app to add",
    no_active_sessions: "No active media sessions found",
    list_empty_hint: "List is empty — pick an active app above or type one below",
    add_manually_label: "Can't find your app? Type it below:",
    placeholder_spotify: "e.g. Spotify.exe",
    placeholder_chrome: "e.g. Chrome.exe",
    remove_btn: "Remove",
    toast_refreshed: "Taskbar position refreshed",
    toast_app_added: "Application added to list",
    toast_app_removed: "Application removed from list",
    about_subtitle: "Lightweight native media & synced lyrics widget for Windows 11 taskbar",
    about_status_title: "System & Status",
    about_theme: "Theme & Accent",
    about_theme_dark: "Dark",
    about_theme_light: "Light",
    about_active_filter: "Active Filter",
    about_engine: "Render Engine",
    about_engine_val: "Native Rust · Direct2D · DWM Mica Alt",
    about_active_track: "Now Playing",
    about_idle: "No active media",
    lyrics_desc: "Live synced lyrics on taskbar and flyout",
    position_desc: "Align widget to the left or right of taskbar",
    startup_desc: "Launch automatically when you sign in",
    language: "Language",
    language_desc: "Interface language",
    lang_auto: "Auto",
    add_btn: "Add",
};

static LANG_OVERRIDE: AtomicU8 = AtomicU8::new(255); // 255 = uninitialized

fn lang_to_u8(l: AppLanguage) -> u8 {
    match l {
        AppLanguage::Auto => 0,
        AppLanguage::Tr => 1,
        AppLanguage::En => 2,
    }
}

pub fn set_language_cache(lang: AppLanguage) {
    LANG_OVERRIDE.store(lang_to_u8(lang), Ordering::Relaxed);
}

fn system_is_tr() -> bool {
    static SYS_TR: OnceLock<bool> = OnceLock::new();
    *SYS_TR.get_or_init(|| {
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        (lang_id & 0x03FF) == 0x001F // LANG_TURKISH
    })
}

pub fn strings() -> &'static Strings {
    let cached = LANG_OVERRIDE.load(Ordering::Relaxed);
    let mode = if cached == 255 {
        let loaded = lang_to_u8(settings::get_language());
        LANG_OVERRIDE.store(loaded, Ordering::Relaxed);
        loaded
    } else {
        cached
    };
    let is_tr = match mode {
        1 => true,
        2 => false,
        _ => system_is_tr(),
    };
    if is_tr {
        &TR
    } else {
        &EN
    }
}
