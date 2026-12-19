# Spotify Taskbar Widget

A lightweight, native Windows 11 taskbar media widget for Spotify with live synced lyrics and a translucent blur flyout. Single standalone `.exe` (~574 KB), ~7 MB RAM, 0% idle CPU — no installer or external runtimes required.

## Download & Quick Start

1. Download **`spotify-taskbar-widget.exe`** from the [Latest Release](https://github.com/RogRogue/spotify-taskbar-widget/releases/latest).
2. Move the file to a permanent folder (for example, `Documents\SpotifyTaskbarWidget\`) and double-click it to launch.
3. Play any track in Spotify — the widget appears automatically on the left side of the Windows 11 taskbar.

> **Note:** Because the release executable is unsigned, Windows SmartScreen may show a warning on first launch. Click **More info** → **Run anyway**.

## Features

- **Taskbar widget:** Displays album cover, track title, artist, Play/Pause, and Next controls directly in the Windows 11 taskbar.
- **Live synced lyrics:** Automatically fetches time-synced lyrics via [LRCLIB](https://lrclib.net/) with smooth scrolling and local caching; can be toggled anytime.
- **Translucent flyout:** Click the widget to open a blur-behind media card with larger album art, clickable seek bar, and Previous / Play-Pause / Next controls.
- **System tray & right-click menu:** Toggle synced lyrics, enable/disable **Start with Windows**, open Spotify, refresh widget position, or exit.
- **Native & lightweight:** Standalone ~574 KB Windows binary (~7 MB RAM, 0% idle CPU) with zero .NET, Electron, or WebView2 overhead.

## Controls

| Action | Result |
| --- | --- |
| `Left-click` cover or track text | Open / close media flyout |
| `Left-click` Play/Pause or Next | Control Spotify playback |
| `Left-click` album art in flyout | Bring Spotify window to front |
| `Left-click` progress bar in flyout | Seek to position |
| `Right-click` widget or tray icon | Open settings menu |
| `Double-click` tray icon | Open / focus Spotify |

## Requirements

- Windows 11 (64-bit)
- Spotify desktop app (media controls and metadata are read via Windows SMTC)

## Troubleshooting & Uninstall

- **Widget not visible?** The widget hides automatically when Spotify is closed or has no active session. Start playing a track in Spotify to display it.
- **Start with Windows:** Enable it from the right-click or system tray menu. Keep `spotify-taskbar-widget.exe` in the same folder after enabling it.
- **Uninstall:** Disable **Start with Windows**, choose **Exit** from the tray menu, and delete `spotify-taskbar-widget.exe`. Optionally delete cached lyrics at `%LOCALAPPDATA%\SpotifyTaskbarWidget\lyrics-cache` and the registry key `HKCU\Software\SpotifyTaskbarWidget`.

## Build from Source (Developers)

Built with Rust, `windows-rs`, Direct2D/DirectWrite, WIC, WinRT SMTC, and WinHTTP.

```powershell
cargo build --release
.\target\release\spotify-taskbar-widget.exe
```

To inspect the UI without an active Spotify session:

```powershell
.\target\release\spotify-taskbar-widget.exe --preview
.\target\release\spotify-taskbar-widget.exe --preview-flyout
```
