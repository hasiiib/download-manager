<div align="center">

<img src="src-tauri/icons/128x128.png" width="88" alt="Namao logo">

# Namao

**A fast, free and open source download manager for Windows, macOS and Linux.**

Files, videos and torrents in one simple app, with a browser extension for Chrome, Edge, Brave and Firefox.

[![Windows](https://img.shields.io/badge/Windows-Download-0d8a5a?style=for-the-badge)](https://github.com/hasiiib/namao/releases/latest/download/Namao-Windows-setup.exe)
[![macOS](https://img.shields.io/badge/macOS-Download-0d8a5a?style=for-the-badge)](https://github.com/hasiiib/namao/releases/latest/download/Namao-macOS.dmg)
[![Linux](https://img.shields.io/badge/Linux-Download-0d8a5a?style=for-the-badge)](https://github.com/hasiiib/namao/releases/latest/download/Namao-Linux.deb)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/main-dark.png">
  <img src="docs/screenshots/main-light.png" alt="Namao download manager with three files downloading and the total speed at the top" width="860">
</picture>

</div>

## Install

Use a download button above and open the file, or install from the terminal:

<details>
<summary><kbd>&nbsp; <b>Show install commands</b> &nbsp;</kbd></summary>

**Windows** (PowerShell)

```powershell
curl.exe -fLo "$env:TEMP\Namao-setup.exe" https://github.com/hasiiib/namao/releases/latest/download/Namao-Windows-setup.exe; & "$env:TEMP\Namao-setup.exe"
```

**macOS** (Terminal)

```sh
curl -fLo /tmp/Namao.dmg https://github.com/hasiiib/namao/releases/latest/download/Namao-macOS.dmg && hdiutil attach -quiet -nobrowse -mountpoint /tmp/Namao /tmp/Namao.dmg && ditto /tmp/Namao/Namao.app /Applications/Namao.app; hdiutil detach -quiet /tmp/Namao; open /Applications/Namao.app
```

**Linux** (Ubuntu, Debian, Mint)

```sh
curl -fLo /tmp/Namao.deb https://github.com/hasiiib/namao/releases/latest/download/Namao-Linux.deb && sudo apt install -y /tmp/Namao.deb
```

</details>

> The installers aren't code-signed, so the system may warn you the first time.
> **Windows:** choose *More info*, then *Run anyway*. **macOS:** open *System Settings, Privacy & Security* and choose *Open Anyway*.

## Features

- **Downloads faster.** Splits each file into up to 16 parts and resumes after a dropped connection or a restart.
- **Saves videos.** Paste a link from YouTube, Facebook, TikTok or 1,000 other sites and pick a quality, up to 4K or MP3. Playlists and subtitles work too.
- **Handles torrents.** Magnet links and .torrent files, and you choose which files to get.
- **Works from your browser.** Takes over downloads and puts a small Namao button on videos.
- **Keeps things in order.** Sorts files into folders, and runs queues on a schedule.
- **Stays out of the way.** Speed limits, light and dark themes, and updates from inside the app.

<p align="center"><img src="docs/screenshots/add-video.png" alt="Adding a YouTube link and choosing a quality" width="760"></p>

## Browser extension

The extension comes with Namao, so there is nothing else to download. Namao offers to set it up when you first open it. You can also find it in **Settings > Browser**. It works in Chrome, Edge, Brave, Vivaldi, Opera and Firefox (version 140 or newer).

- **Firefox:** click **Add to Firefox** and choose **Add**.
- **Chrome, Edge, Brave and others:** click **Add**, turn on **Developer mode** on the page that opens, and drag the extension onto it from the small Namao window.

<p align="center"><img src="docs/screenshots/extension.png" alt="The Namao button on a video, with its quality menu" width="760"></p>

## Good to know

- Press <kbd>Ctrl</kbd>+<kbd>V</kbd> (<kbd>⌘V</kbd> on a Mac) in Namao to download the link you copied. Press <kbd>?</kbd> for all shortcuts.
- The first video asks to install a small free tool, [yt-dlp](https://github.com/yt-dlp/yt-dlp).
- Drive C filling up? Set **Settings > General > Temporary folder** and the download folder to another drive. Leftover files are deleted automatically.
- Found a problem or have an idea? [Open an issue](https://github.com/hasiiib/namao/issues).
- Download only what you have the right to.

<sub>Released under the [MIT License](LICENSE). Uses [aria2](https://github.com/aria2/aria2) (GPL-2.0-or-later) as a separate program and the [Inter](https://rsms.me/inter/) typeface (SIL Open Font License). The video in the screenshots is Big Buck Bunny, © Blender Foundation, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).</sub>
