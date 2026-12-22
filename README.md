<div align="center">

<img src="docs/icon.png" alt="Nuggetly icon" width="88" height="88" />

# Nuggetly

A lightweight Windows 11 taskbar media player with live synced lyrics.

[![Windows 11](https://img.shields.io/badge/Windows-11%20(64--bit)-0078D4?style=flat-square&logo=windows11&logoColor=white)](https://github.com/RogRogue/nuggetly/releases/latest)
[![Release](https://img.shields.io/github/v/release/RogRogue/nuggetly?style=flat-square&color=E12D4B)](https://github.com/RogRogue/nuggetly/releases/latest)
[![UI](https://img.shields.io/badge/UI-Rust%20%2B%20WPF--UI%20(Mica)-7A112B?style=flat-square)](https://github.com/RogRogue/nuggetly/releases/latest)

**[Download](https://github.com/RogRogue/nuggetly/releases/latest)** · [Features](#features) · [Screenshots](#screenshots) · [Install](#install) · [FAQ](#faq)

<br />

<img src="docs/settings-appearance.png" alt="Nuggetly Settings — Appearance page with live preview" width="780" />

<sub>Appearance settings with a real-time **Live Preview** of the taskbar widget</sub>

</div>

---

## Features

- **Taskbar widget** — Lives directly in the Windows 11 taskbar with album art, track info, and previous/play/next controls. Hide the controls for a minimal bar, move it to the left or right, or pick which monitor's taskbar hosts it.
- **Live synced lyrics** — Shows synced lyrics from [LRCLIB](https://lrclib.net/) on the taskbar and in the pop-up player, cached locally after the first play.
- **Pop-up player** — Click the widget to open a compact player with a five-line lyrics view, seek bar, full playback controls, and a mute button.
- **Live Preview** — Tune the look in Settings → Appearance and see the taskbar widget update in real time before you close the window.
- **Deep customization** — Accent color from the cover, Windows, or a custom color, adjustable background opacity, cover art and control toggles, single-line compact mode, reduced motion, and left/right placement.
- **Media source filtering** — Choose which apps appear using an allow list or block list. Track apps even when they're not currently playing.
- **Fluent 2 Settings** — Native Rust core paired with a Windows 11 WPF-UI + Mica Settings window that supports light and dark themes, English and Turkish, and closes completely when dismissed (0 MB overhead in tray).
- **Lightweight & self-updating** — ~1 MB executable and ~25 MB RAM in tray. Checks once a day for updates you can install in one click.

---

## Screenshots

<div align="center">
  <img src="docs/flyout-preview.png" alt="Pop-up player with synced lyrics, seek bar, and playback controls" width="400" />
  <br />
  <sub>Pop-up player with synced lyrics, seek bar, playback controls, and the taskbar widget</sub>
</div>

<br />

<table>
  <tr>
    <td align="center" valign="top" width="50%">
      <img src="docs/settings-general.png" alt="Nuggetly Settings — General page" width="100%" />
      <sub>General — taskbar position, target monitor, small taskbar mode, language, startup, and fullscreen hiding</sub>
    </td>
    <td align="center" valign="top" width="50%">
      <img src="docs/settings-media.png" alt="Nuggetly Settings — Media Sources page" width="100%" />
      <sub>Media Sources — allow list or block list for apps that can show media</sub>
    </td>
  </tr>
</table>

---

## Install

Requires **Windows 11 (64-bit)** and Spotify or another media app supported by Windows.

### Installer (Recommended)
1. Download **`Nuggetly-win-Setup.exe`** from [Releases](https://github.com/RogRogue/nuggetly/releases/latest) and run it.
2. Nuggetly installs in a couple of seconds, automatically sets up the `.NET 8 Desktop Runtime` if missing, and launches right away.

### Portable
1. Download **`Nuggetly-win-Portable.zip`** from [Releases](https://github.com/RogRogue/nuggetly/releases/latest).
2. Extract it to a folder you won't clear out (like `Documents\Nuggetly\`) and open `nuggetly.exe`.
   *(Requires the [.NET 8 Desktop Runtime](https://dotnet.microsoft.com/en-us/download/dotnet/8.0).)*

Click the tray icon anytime to open Settings, or right-click it for quick toggles and updates.

> Windows SmartScreen may appear the first time because the files are unsigned. Click **More info**, then **Run anyway**.

---

## FAQ

<details>
<summary><b>Nothing shows up on my taskbar.</b></summary>
<br />
Nuggetly stays hidden until a matching media app starts playing. Play a song in Spotify, or open Settings from the tray icon and check your Media Sources allow/block list.
</details>

<details>
<summary><b>How do I change how Nuggetly looks?</b></summary>
<br />
Open Settings → <b>Appearance</b>. Toggle lyrics, playback controls, cover art, compact mode, and reduced motion, and adjust background opacity or accent color while the <b>Live Preview</b> updates instantly.
</details>

<details>
<summary><b>How do I run it at startup?</b></summary>
<br />
Open Settings from the tray icon and turn on <b>Start with Windows</b>.
</details>

<details>
<summary><b>How do I remove it?</b></summary>
<br />
<b>Installer:</b> Uninstall <b>Nuggetly</b> from Windows <b>Settings → Apps → Installed apps</b> (this also clears the startup entry).<br />
<b>Portable:</b> Turn off <b>Start with Windows</b> in Settings, click <b>Exit</b>, and delete the extracted folder.<br />
<i>Optional:</i> delete cached lyrics at <code>%LOCALAPPDATA%\Nuggetly\lyrics-cache</code> and the registry key <code>HKCU\Software\Nuggetly</code>.
</details>
