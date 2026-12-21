<div align="center">

<img src="docs/icon.png" alt="Nuggetly icon" width="88" height="88" />

# Nuggetly

A lightweight Windows 11 taskbar media player with live synced lyrics.

[![Windows 11](https://img.shields.io/badge/Windows-11%20(64--bit)-0078D4?style=flat-square&logo=windows11&logoColor=white)](https://github.com/RogRogue/nuggetly/releases/latest)
[![Release](https://img.shields.io/github/v/release/RogRogue/nuggetly?style=flat-square&color=E12D4B)](https://github.com/RogRogue/nuggetly/releases/latest)
[![UI](https://img.shields.io/badge/UI-Rust%20%2B%20WPF--UI%20(Mica)-7A112B?style=flat-square)](https://github.com/RogRogue/nuggetly/releases/latest)

**[Download](https://github.com/RogRogue/nuggetly/releases/latest)** · [Features](#features) · [Install](#install) · [FAQ](#faq)

<br />

<img src="docs/settings-mica.png" alt="Nuggetly Settings" width="760" />

</div>

---

## Features

- Lives directly in the Windows 11 taskbar with album art, track info, and previous/play/next buttons. Hide the buttons for a minimal bar, or move it between the left and right sides.
- Shows live synced lyrics from [LRCLIB](https://lrclib.net/) on the taskbar and in the pop-up player, cached locally after the first play.
- Clicking the bar opens a compact player with a five-line lyrics view, seek bar, and full playback controls.
- Lets you choose which apps appear using an allow list or block list, including apps currently playing audio.
- Matches your Windows light or dark theme and comes in English and Turkish.
- Native Rust core (~1 MB, ~25 MB RAM in tray) paired with a Windows 11 Fluent 2 (WPF-UI + Mica) Settings window that closes completely when dismissed (0 MB overhead in tray).
- Checks once a day for updates you can install in one click.

<div align="center">
  <img src="docs/flyout-preview.png" alt="Media flyout with synced lyrics" width="420" /><br />
  <sub>Pop-up player with synced lyrics and seek bar</sub>
</div>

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
Nuggetly stays hidden until a matching media app starts playing. Play a song in Spotify, or open Settings from the tray icon and check your Media Sources list.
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
