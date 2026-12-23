# Namao

Namao (নামাও, "bring it down") is a fast download manager for macOS, Windows and Linux. It splits each file into parts and downloads them over many connections at once, resumes broken downloads, runs queues on a schedule, takes over downloads from your browser, and saves videos from YouTube and over 1,000 other sites.

## Features

**Speed and reliability**
- Up to 16 connections per file, with automatic retries and fast reconnects
- Resume after a network drop, a crash or a restart
- Torrents use DHT, peer exchange, local peer discovery and a list of public trackers to find peers quickly
- Refresh an expired download address without losing progress
- Global speed limiter (one click on the speed chart or in the tray) and per-download limits
- Proxy support (HTTP, HTTPS, SOCKS5), saved site logins, custom headers, cookies and referrer

**Queues and scheduler**
- Any number of queues, each with its own order and number of downloads at the same time
- "Download later" puts a link straight into the queue you pick
- Schedule a queue to start at a set time, pause at a set time, and repeat on chosen weekdays
- When a queue finishes: quit Namao, sleep, hibernate or shut down, with 60 seconds to cancel

**Organising**
- Automatic categories (Compressed, Documents, Music, Programs, Videos, Images), each with its own folder
- "Always save this category here" from the download window
- Duplicate detection and a choice of rename or overwrite
- Search, sorting, multi-select, keyboard shortcuts, and light and dark themes

**Sources**
- HTTP, HTTPS, FTP, SFTP, BitTorrent (magnet and .torrent, with file selection) and Metalink
- Batch download from a pasted list, a text file, or a numbered pattern like `photo[001-120].jpg`
- Site grabber: list every file a page (and the pages it links to) points to, then download the ones you pick
- RSS feeds that can download new items automatically
- Video sites through yt-dlp: quality presets up to 4K, MP3 and M4A audio, playlists, subtitles and browser cookies for private videos

**Integration**
- Browser extension for Chrome, Edge, Brave and Firefox: takes over downloads, adds a "Download video" button over videos, and adds right-click menus
- A floating drop box that stays on top: drag links onto it from any app
- Offers to download links you copy to the clipboard
- Live speed chart, plus progress on the Dock or taskbar icon
- A card with Open and Folder buttons when a download finishes
- Tray or menu bar icon, start at sign-in, notifications with an optional sound
- Checksum verification (MD5, SHA-1, SHA-256, SHA-512) and an optional antivirus scan of finished files

**Updates**
- Namao checks GitHub for a new release when it opens. You choose Download now, Later or Skip this version. The installer downloads inside Namao and runs when you click Install.

## Install

Download the installer for your system from the [Releases page](https://github.com/hasiiib/download-manager/releases/latest):

| System | File | Installs to |
| --- | --- | --- |
| macOS 10.15 or later (Apple silicon and Intel) | `Namao_x.y.z_universal.dmg` | `/Applications` |
| Windows 10 or 11 | `Namao_x.y.z_x64-setup.exe` or `.msi` | `C:\Program Files\Namao` |
| Ubuntu or Debian | `Namao_x.y.z_amd64.deb` | `/usr/bin`, via the system package manager |
| Fedora or openSUSE | `Namao-x.y.z-1.x86_64.rpm` | `/usr/bin`, via the system package manager |

Namao always installs into the system's own applications folder, so it can't be deleted by accident with your downloads. On macOS, if you open it straight from the disk image or the Downloads folder, Namao offers to move itself into Applications.

The macOS and Windows builds include the download engine. On Linux the package installs `aria2` from your distribution.

The builds are not code-signed. On macOS, right-click the app and choose Open the first time. On Windows, choose More info, then Run anyway.

### Browser extension

Open Namao, go to **Settings > Browser**, and save the extension for your browser.

- **Chrome, Edge, Brave:** open `chrome://extensions`, turn on Developer mode, choose **Load unpacked**, and select the saved folder.
- **Firefox:** open `about:debugging#/runtime/this-firefox`, choose **Load Temporary Add-on**, and select `manifest.json` in the saved folder.

## Keyboard shortcuts

| Action | macOS | Windows and Linux |
| --- | --- | --- |
| Add a download | ⌘N | Ctrl+N |
| Download the link on the clipboard | ⌘V | Ctrl+V |
| Search | ⌘F | Ctrl+F |
| Scheduler | ⌘J | Ctrl+J |
| Settings | ⌘, | Ctrl+, |
| Pause or resume the selection | Space | Space |
| Open the finished file | Return | Enter |
| Show or hide details | I | I |
| Delete | ⌘⌫ | Delete |
| All shortcuts | ? | ? |

## Build from source

Requirements: Node.js 20 or later, Rust 1.85 or later, and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your system.

```sh
npm install
npm run engine        # macOS: builds aria2 from source. Windows: downloads it. Linux: nothing to do.
npm run tauri dev     # run in development
npm run tauri build   # build installers into src-tauri/target/release/bundle
```

For a macOS build that runs on both Apple silicon and Intel:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run tauri build -- --target universal-apple-darwin
```

On Linux, install `aria2` first (`sudo apt install aria2`) and the WebKitGTK libraries listed in the Tauri prerequisites.

Run the tests with `npm test`.

## Publishing a release

The **Build Namao** GitHub Actions workflow builds all three platforms. It runs only when started by hand. With **release** turned on, it publishes a GitHub release with every installer, and Namao's update checker offers it to everyone.

```sh
npm run bump -- 1.1.0                 # set the new version everywhere
git commit -am "Release 1.1.0" && git push
gh workflow run build.yml -f release=true
```

## Project layout

```
src/                 React interface
src-tauri/src/       Rust backend: engine, downloads, queues, media, feeds, grabber, browser bridge, updates, tray
browser-extension/   Extension source and the two manifests
scripts/             Engine preparation, extension packaging and version bumps
```

Settings and download history are stored in the system's app data folder. You can find it under **Settings > Advanced and about**.

## Licenses

Namao bundles [aria2](https://github.com/aria2/aria2) (GPL-2.0-or-later) as a separate program on macOS and Windows. Its source code is available from the aria2 project, and `scripts/prepare-engine.mjs` shows exactly which release is used and how it is built. Video downloads use [yt-dlp](https://github.com/yt-dlp/yt-dlp) (Unlicense), which Namao downloads on first use.
