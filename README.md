<div align="center">

<img src="docs/icon.png" alt="Nuggetly icon" width="88" height="88" />

# Nuggetly

**A lightweight, native Windows 11 taskbar media player with live synced lyrics, Ruby Velvet Mica Alt glass, and zero bloat.**

[![Platform](https://img.shields.io/badge/Windows-11%20(64--bit)-0078D4?style=flat-square&logo=windows11&logoColor=white)](https://github.com/RogRogue/nuggetly/releases/latest)
[![Release](https://img.shields.io/github/v/release/RogRogue/nuggetly?style=flat-square&color=E12D4B)](https://github.com/RogRogue/nuggetly/releases/latest)
[![Size](https://img.shields.io/badge/Single%20.exe-~1%20MB-7A112B?style=flat-square)](https://github.com/RogRogue/nuggetly/releases/latest)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-24292F?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)

**[Download Latest Release](https://github.com/RogRogue/nuggetly/releases/latest)** · [Features](#features) · [Quick Start](#quick-start) · [Controls](#controls) · [FAQ](#faq--troubleshooting)

<br />

<img src="docs/settings-general.png" alt="Nuggetly Settings" width="760" />

</div>

---

## Features

- **Native Taskbar Player** — Sits cleanly inside the Windows 11 taskbar with album art, scrolling title/artist, and **Previous / Play-Pause / Next** controls. Toggle controls off anytime for a minimal view, and align **Left** or **Right**.
- **Built-in Auto-Updater** — Checks GitHub Releases once a day in the background with zero extra dependencies, shows update status in Settings and the tray context menu, and updates cleanly in place with one click.
- **Live Synced Lyrics** — Fetches time-synced lyrics automatically from [LRCLIB](https://lrclib.net/) with smooth transitions and local caching. Toggle lyrics on or off with a single click.
- **Translucent Media Flyout** — Click the widget to open a compact blur-behind player card featuring larger album art, a 5-line synced lyrics view, clickable seek bar, and full transport controls.
- **Ruby Velvet Mica Alt Settings** — A Fluent 2 settings window with native Windows 11 Mica Alt backdrop, crimson-ruby tinted accents, smooth 60 fps transitions, a live taskbar preview, automatic **Dark / Light** theme support, and **English / Turkish** UI.
- **Smart Media Source Filtering** — Choose between **Allow List** and **Block List**, pick currently playing apps from a live dropdown, or add custom executables manually (e.g. `Spotify.exe`, `Chrome.exe`).
- **Tiny Footprint** — Standalone **~1 MB** executable using roughly **12 MB private RAM** and **0% idle CPU**. No installer, no Electron, no WebView2, no .NET runtime.

---

## Visual Preview

<table>
  <tr>
    <td align="center" width="58%">
      <img src="docs/settings-media.png" alt="Media Sources filtering page" width="100%" /><br />
      <sub><b>Media Sources</b> — Allow List / Block List with live session detection</sub>
    </td>
    <td align="center" width="42%">
      <img src="docs/flyout-preview.png" alt="Translucent media flyout with synced lyrics" width="100%" /><br />
      <sub><b>Media Flyout</b> — Blur-behind controls & 5-line synced lyrics</sub>
    </td>
  </tr>
</table>

---

## Quick Start

1. Download **`nuggetly.exe`** from the [**Latest Release**](https://github.com/RogRogue/nuggetly/releases/latest).
2. Place it in a permanent folder (for example, `Documents\Nuggetly\`) and double-click to run.
3. Play a song in Spotify (or any allowed media app). The widget appears automatically on your Windows 11 taskbar.
4. Click the icon in the **system tray** anytime to open Settings, customize placement, toggle lyrics, or enable **Start with Windows**.

> **Windows SmartScreen:** Because the release binary is unsigned, Windows may display a prompt on first launch. Click **More info** → **Run anyway**.

---

## Controls

| Action | Result |
| --- | --- |
| `Left-click` cover or track text | Open / close the media flyout |
| `Left-click` Previous / Play-Pause / Next | Control playback directly from the taskbar (can be hidden in Settings) |
| `Middle-click` widget | Toggle Play / Pause |
| `Scroll wheel` on widget or flyout | Adjust Spotify volume with inline HUD |
| `Left-click` album art in flyout | Bring Spotify window to front |
| `Left-click` progress bar in flyout | Seek to that timestamp |
| `Right-click` widget | Open quick context menu |
| `Left-click` system tray icon | Open Settings window |
| `Right-click` system tray icon | Open quick context menu (Settings, toggles, position, updates, Exit) |
| `Double-click` system tray icon | Open / focus Spotify |

---

## Requirements

- **Windows 11** (64-bit)
- **Spotify Desktop** or any media app supporting Windows System Media Transport Controls (SMTC)
- Internet access is only used to fetch synced lyrics from LRCLIB (cached locally afterwards)

---

## FAQ & Troubleshooting

<details>
<summary><b>The widget isn't visible on my taskbar.</b></summary>
<br />
The widget automatically hides when no allowed media app is active. Start playing a track in Spotify, or open Settings from the system tray icon and verify your <b>Media Sources</b> filter settings.
</details>

<details>
<summary><b>How do I start it automatically with Windows?</b></summary>
<br />
Open Settings from the system tray icon and toggle <b>Start with Windows</b> on. Keep <code>nuggetly.exe</code> in the same folder afterwards so the startup entry stays valid.
</details>

<details>
<summary><b>How do I uninstall it cleanly?</b></summary>
<br />
1. Disable <b>Start with Windows</b> in Settings.<br />
2. Choose <b>Exit</b> from the Settings sidebar or right-click menu.<br />
3. Delete <code>nuggetly.exe</code>.<br />
4. <i>Optional:</i> Remove cached lyrics at <code>%LOCALAPPDATA%\Nuggetly\lyrics-cache</code> and registry key <code>HKCU\Software\Nuggetly</code>.
</details>

---

<details>
<summary><b>Build from Source (Developers)</b></summary>

<br />

Built with Rust, `windows-rs`, Direct2D / DirectWrite, WIC, WinRT SMTC, and WinHTTP.

```powershell
cargo test
cargo build --release
.\target\release\nuggetly.exe
```

Preview flags (no active Spotify session required):

```powershell
.\target\release\nuggetly.exe --preview
.\target\release\nuggetly.exe --preview-flyout
.\target\release\nuggetly.exe --preview-settings
.\target\release\nuggetly.exe --preview-settings-media
.\target\release\nuggetly.exe --preview-settings-about
.\target\release\nuggetly.exe --preview-settings --preview-light
```

</details>
