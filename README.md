<div align="center">

<img src="docs/icon.png" alt="Nuggetly icon" width="88" height="88" />

# Nuggetly

A small Windows 11 taskbar media player with live synced lyrics.

[![Windows 11](https://img.shields.io/badge/Windows-11%20(64--bit)-0078D4?style=flat-square&logo=windows11&logoColor=white)](https://github.com/RogRogue/nuggetly/releases/latest)
[![Release](https://img.shields.io/github/v/release/RogRogue/nuggetly?style=flat-square&color=E12D4B)](https://github.com/RogRogue/nuggetly/releases/latest)
[![Size](https://img.shields.io/badge/Portable-~1%20MB-7A112B?style=flat-square)](https://github.com/RogRogue/nuggetly/releases/latest)

**[Download](https://github.com/RogRogue/nuggetly/releases/latest)** · [Features](#features) · [Install](#install) · [Controls](#controls) · [FAQ](#faq)

<br />

<img src="docs/settings-general.png" alt="Nuggetly Settings" width="760" />

</div>

---

## Features

- Lives directly in the Windows 11 taskbar with album art, track info, and previous/play/next buttons. Hide the buttons for a minimal bar, or move it between the left and right sides.
- Shows live synced lyrics from [LRCLIB](https://lrclib.net/) on the taskbar and in the pop-up player, cached locally after the first play.
- Clicking the bar opens a compact player with a five-line lyrics view, seek bar, and full playback controls.
- Lets you choose which apps appear using an allow list or block list, including apps currently playing audio.
- Matches your Windows light or dark theme and comes in English and Turkish.
- Ships as a single ~1 MB portable file (~12 MB RAM) and checks once a day for updates you can install in one click.

<table>
  <tr>
    <td align="center" width="58%">
      <img src="docs/settings-media.png" alt="Media Sources filtering page" width="100%" /><br />
      <sub>Choose which apps can appear on the taskbar</sub>
    </td>
    <td align="center" width="42%">
      <img src="docs/flyout-preview.png" alt="Media flyout with synced lyrics" width="100%" /><br />
      <sub>Pop-up player with synced lyrics and seek bar</sub>
    </td>
  </tr>
</table>

---

## Install

Requires Windows 11 (64-bit) and Spotify or another media app supported by Windows.

1. Download `nuggetly.exe` from [Releases](https://github.com/RogRogue/nuggetly/releases/latest).
2. Put it in a folder you won't clear out (like `Documents\Nuggetly\`) and open it.
3. Start playing a track. The bar shows up on your taskbar automatically.

Click the tray icon anytime to open Settings, or right-click it for quick toggles and updates.

> Windows SmartScreen may appear the first time because the file is unsigned. Click **More info**, then **Run anyway**.

---

## Controls

| Action | What it does |
| --- | --- |
| Click cover or title | Open or close the pop-up player |
| Click previous / play / next | Control playback (optional, can be hidden) |
| Middle-click the bar | Play or pause |
| Scroll on the bar or pop-up | Adjust Spotify volume |
| Click album art in the pop-up | Bring Spotify to the front |
| Click the progress bar | Jump to that time |
| Right-click the bar or tray icon | Open the quick menu |
| Click the tray icon | Open Settings |
| Double-click the tray icon | Focus Spotify |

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
Open Settings from the tray icon and turn on <b>Start with Windows</b>. Keep <code>nuggetly.exe</code> in the same folder so Windows can find it on sign-in.
</details>

<details>
<summary><b>How do I remove it?</b></summary>
<br />
1. Turn off <b>Start with Windows</b> in Settings.<br />
2. Click <b>Exit</b> in Settings or the tray menu.<br />
3. Delete <code>nuggetly.exe</code>.<br />
4. Optional: delete cached lyrics at <code>%LOCALAPPDATA%\Nuggetly\lyrics-cache</code> and the registry key <code>HKCU\Software\Nuggetly</code>.
</details>
