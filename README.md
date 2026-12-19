# Spotify Taskbar Widget

Lightweight native Windows 11 taskbar media widget for Spotify, written in Rust using `windows-rs`, Direct2D/DirectWrite, WIC, WinRT SMTC, and WinHTTP.

## Features

- Native `WS_CHILD` Windows 11 taskbar integration (`Shell_TrayWnd`) with Play/Pause and Next controls
- Translucent blur-behind flyout card with album art, seekable progress bar, and transport controls
- Synced lyrics via LRCLIB with local caching and smooth marquee scrolling
- System tray icon and context menu (toggle lyrics, start with Windows, open Spotify, refresh position, exit)
- Single native release binary (~0.56 MB), low memory footprint, and 0% idle CPU

## Requirements

- Windows 11 (x86_64)
- Rust toolchain (`cargo`)

## Build & Run

```powershell
cargo build --release
.\target\release\spotify-taskbar-widget.exe
```

To inspect the UI without an active Spotify session:

```powershell
.\target\release\spotify-taskbar-widget.exe --preview
.\target\release\spotify-taskbar-widget.exe --preview-flyout
```

## Settings

- `HKCU\Software\SpotifyTaskbarWidget` (`ShowLyrics`) — toggles synced lyrics display
- `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (`SpotifyTaskbarWidget`) — written only when **Start with Windows** is enabled
