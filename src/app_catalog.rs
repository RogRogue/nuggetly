#[derive(Clone, Copy, Debug)]
pub struct AppDefinition {
    pub token: &'static str,
    pub display_name: &'static str,
    pub aumid_aliases: &'static [&'static str],
    pub audio_session_aliases: &'static [&'static str],
    pub process_exe: &'static str,
}

pub const SUPPORTED_APPS: &[AppDefinition] = &[
    AppDefinition {
        token: "spotify",
        display_name: "Spotify",
        aumid_aliases: &["spotify"],
        audio_session_aliases: &["spotify.exe"],
        process_exe: "Spotify.exe",
    },
    AppDefinition {
        token: "msedge",
        display_name: "Microsoft Edge",
        aumid_aliases: &["msedge"],
        audio_session_aliases: &["msedge.exe"],
        process_exe: "msedge.exe",
    },
    AppDefinition {
        token: "chrome",
        display_name: "Google Chrome",
        aumid_aliases: &["chrome"],
        audio_session_aliases: &["chrome.exe"],
        process_exe: "chrome.exe",
    },
    AppDefinition {
        token: "firefox",
        display_name: "Firefox",
        aumid_aliases: &["firefox"],
        audio_session_aliases: &["firefox.exe"],
        process_exe: "firefox.exe",
    },
    AppDefinition {
        token: "brave",
        display_name: "Brave",
        aumid_aliases: &["brave"],
        audio_session_aliases: &["brave.exe"],
        process_exe: "brave.exe",
    },
    AppDefinition {
        token: "applemusic",
        display_name: "Apple Music",
        aumid_aliases: &["applemusic", "apple.music"],
        audio_session_aliases: &["applemusic.exe", "appleinc.applemusic"],
        process_exe: "AppleMusic.exe",
    },
    AppDefinition {
        token: "vlc",
        display_name: "VLC",
        aumid_aliases: &["vlc"],
        audio_session_aliases: &["vlc.exe"],
        process_exe: "vlc.exe",
    },
    AppDefinition {
        token: "opera",
        display_name: "Opera",
        aumid_aliases: &["opera"],
        audio_session_aliases: &["opera.exe"],
        process_exe: "opera.exe",
    },
    AppDefinition {
        token: "youtubemusic",
        display_name: "YouTube Music",
        aumid_aliases: &[
            "youtubemusic",
            "youtube-music",
            "ytmdesktop",
            "th-ch.youtube-music",
        ],
        audio_session_aliases: &["youtube music", "ytmdesktop.exe", "pear-desktop.exe"],
        process_exe: "YouTube Music.exe",
    },
    AppDefinition {
        token: "tidal",
        display_name: "TIDAL",
        aumid_aliases: &["tidal"],
        audio_session_aliases: &["tidal.exe"],
        process_exe: "TIDAL.exe",
    },
    AppDefinition {
        token: "deezer",
        display_name: "Deezer",
        aumid_aliases: &["deezer"],
        audio_session_aliases: &["deezer.exe"],
        process_exe: "Deezer.exe",
    },
    AppDefinition {
        token: "zunemusic",
        display_name: "Media Player",
        aumid_aliases: &["microsoft.zunemusic", "zunemusic"],
        audio_session_aliases: &["microsoft.media.player.exe", "music.ui.exe"],
        process_exe: "Microsoft.Media.Player.exe",
    },
    AppDefinition {
        token: "foobar2000",
        display_name: "foobar2000",
        aumid_aliases: &["foobar2000"],
        audio_session_aliases: &["foobar2000.exe"],
        process_exe: "foobar2000.exe",
    },
    AppDefinition {
        token: "musicbee",
        display_name: "MusicBee",
        aumid_aliases: &["musicbee"],
        audio_session_aliases: &["musicbee.exe"],
        process_exe: "MusicBee.exe",
    },
    AppDefinition {
        token: "aimp",
        display_name: "AIMP",
        aumid_aliases: &["aimp"],
        audio_session_aliases: &["aimp.exe"],
        process_exe: "AIMP.exe",
    },
    AppDefinition {
        token: "potplayer",
        display_name: "PotPlayer",
        aumid_aliases: &["potplayer"],
        audio_session_aliases: &["potplayermini64.exe", "potplayermini.exe", "potplayer.exe"],
        process_exe: "PotPlayerMini64.exe",
    },
    AppDefinition {
        token: "mpv",
        display_name: "mpv",
        aumid_aliases: &["mpv"],
        audio_session_aliases: &["mpv.exe"],
        process_exe: "mpv.exe",
    },
    AppDefinition {
        token: "vivaldi",
        display_name: "Vivaldi",
        aumid_aliases: &["vivaldi"],
        audio_session_aliases: &["vivaldi.exe"],
        process_exe: "vivaldi.exe",
    },
    AppDefinition {
        token: "zen",
        display_name: "Zen Browser",
        aumid_aliases: &["zen-browser", "app.zen_browser", "zen.exe"],
        audio_session_aliases: &["zen.exe"],
        process_exe: "zen.exe",
    },
    AppDefinition {
        token: "arc",
        display_name: "Arc",
        aumid_aliases: &["thebrowsercompany.arc", "arc.exe"],
        audio_session_aliases: &["arc.exe"],
        process_exe: "Arc.exe",
    },
    AppDefinition {
        token: "itunes",
        display_name: "iTunes",
        aumid_aliases: &["itunes"],
        audio_session_aliases: &["itunes.exe"],
        process_exe: "iTunes.exe",
    },
];

pub fn by_token(token: &str) -> Option<&'static AppDefinition> {
    SUPPORTED_APPS
        .iter()
        .find(|app| app.token.eq_ignore_ascii_case(token.trim()))
}

pub fn token_from_aumid(aumid_lower: &str) -> Option<&'static str> {
    SUPPORTED_APPS
        .iter()
        .find(|app| {
            app.aumid_aliases
                .iter()
                .any(|alias| aumid_lower.contains(alias))
        })
        .map(|app| app.token)
}

pub fn matches_audio_session(session_id_lower: &str, token: &str) -> bool {
    let token = token.trim().to_ascii_lowercase();
    if token.is_empty() {
        return session_id_lower.contains("spotify.exe");
    }
    if let Some(app) = by_token(&token) {
        return app
            .audio_session_aliases
            .iter()
            .any(|alias| session_id_lower.contains(alias));
    }
    session_id_lower.contains(&format!("{token}.exe")) || session_id_lower.contains(&token)
}

pub fn process_exe(token: &str) -> String {
    let token = token.trim().to_ascii_lowercase();
    if token.is_empty() {
        return "Spotify.exe".to_string();
    }
    if let Some(app) = by_token(&token) {
        return app.process_exe.to_string();
    }
    if token.ends_with(".exe") {
        token
    } else {
        format!("{token}.exe")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_app_aliases_share_one_definition() {
        for app in SUPPORTED_APPS {
            assert_eq!(by_token(app.token).map(|found| found.token), Some(app.token));
            assert!(!app.display_name.is_empty());
            assert!(!app.process_exe.is_empty());
            assert_eq!(process_exe(app.token), app.process_exe);
            for alias in app.aumid_aliases {
                assert_eq!(token_from_aumid(alias), Some(app.token));
            }
            for alias in app.audio_session_aliases {
                assert!(matches_audio_session(alias, app.token));
            }
        }
    }
}
