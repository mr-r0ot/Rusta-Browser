# Rusta Browser

<p align="center">
  <img src="assets/logo.png" width="128" alt="Rusta logo">
</p>

<h3 align="center">A calmer way to browse.</h3>

<p align="center">
  <b>Windows-native Rust browser · Android APK · Free unlimited VPN inside · Real ad blocking · 100 tabs without the RAM bill.</b>
</p>

<p align="center">
  <a href="https://github.com/mr-r0ot/Rusta-Browser"><img alt="GitHub" src="https://img.shields.io/badge/GitHub-mr--r0ot%2FRusta--Browser-181717?logo=github&logoColor=white"></a>
  <a href="https://github.com/mr-r0ot/Rusta-Browser/actions/workflows/ci.yml"><img alt="Build and test" src="https://github.com/mr-r0ot/Rusta-Browser/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/mr-r0ot/Rusta-Browser/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/mr-r0ot/Rusta-Browser?display_name=release&sort=semver&color=db6b43"></a>
  <a href="https://github.com/mr-r0ot/Rusta-Browser/releases/latest/download/RustaBrowser.exe"><img alt="Windows" src="https://img.shields.io/badge/Windows-10%2F11-0078D6?logo=windows&logoColor=white"></a>
  <a href="https://github.com/mr-r0ot/Rusta-Browser/releases/latest/download/RustaBrowser-android-universal.apk"><img alt="Android APK" src="https://img.shields.io/badge/Android-APK%20v0.2.1-3DDC84?logo=android&logoColor=white"></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-native-000000?logo=rust&logoColor=white">
  <img alt="License" src="https://img.shields.io/badge/license-Apache%202.0-db6b43">
  <img alt="Version" src="https://img.shields.io/badge/version-0.2.1-db6b43">
</p>

<p align="center"><b>فارسی؟</b> <a href="README.fa.md">راهنمای کامل فارسی را اینجا بخوانید</a></p>

---

## This is Rusta

Rusta is what happens when a browser is built from scratch for Windows instead of being another Chromium clone with a new coat of paint. It starts in a blink, keeps the interface out of your way, and remembers everything you were doing. And yes — it comes with its own **free, unlimited VPN** built into the toolbar.

<p align="center">
  <img src="assets/screenshots/rusta-start.png" width="92%" alt="Rusta Start page — clean, fast, native">
</p>

### Three reasons people keep it open

**1. A free VPN with no account, no subscription and no data cap.**
Most browsers either sell you a VPN or give you a few hundred megabytes and call it a day. Rusta gathers public `vless://`, `trojan://` and `ss://` configs from dozens of public Telegram channels, cleans them, tests them in parallel, ranks them by real latency and score, and routes the browser through the best one in one click. When a server drops, Rusta moves to the next best automatically. No signup, no card, no quota imposed by us.

<p align="center">
  <img src="assets/screenshots/vpn-panel.png" width="52%" alt="Rusta VPN panel">
</p>

**2. It stays light — even with 100 tabs.**
Open 100 tabs. Close the laptop. Come back tomorrow. Rusta keeps one tab live, two warm, and everything else as durable metadata instead of 100 sleeping Chromium renderers.

<p align="center">
  <img src="assets/bench/memory-100-tabs.svg" width="86%" alt="Rusta memory with 100 tabs compared with Chrome">
</p>

Measured on a clean profile: **46 MB** for the Rusta shell with 100 Start tabs and **0** WebView2 processes; **~0.41 GB** for the whole process tree with 100 tabs and one live page; **~191 ms** cold start to an interactive Start page. That is why switching tabs feels instant and your laptop fan stays quiet.

**3. Nothing you were doing disappears.**
Tabs, scroll positions, forms, cookies, pinned tabs and every download row are saved atomically with a backup. Kill the app, lose Wi-Fi or reboot Windows: downloads carry on from the exact byte, interrupted rows stay visible, and tabs come back. It is the browser equivalent of saving your game before the boss fight.

---

## Why switch? (Plain-English comparison)

| What you actually feel | Rusta | Chrome | Edge | Firefox |
|---|---|---|---|---|
| **Free unlimited VPN built-in** | ✅ One click, no account, no quota from Rusta | ❌ | ❌ | ❌ (VPN is a paid add-on) |
| **Ad + tracker blocking out of the box** | ✅ EasyList + EasyPrivacy + uBlock filters + PersianBlocker | ❌ | ❌ | ⚠️ Basic tracking protection only |
| **100 tabs without runaway RAM** | ✅ Low, flat memory | ❌ Grows with every tab | ❌ Grows with every tab | ⚠️ Better than Chromium, still grows |
| **Downloads that survive a crash/restart** | ✅ Automatic Range resume + durable journal | ⚠️ Basic | ⚠️ Basic | ⚠️ Basic |
| **Built-in password manager, screenshots, clone page/site, translate, share** | ✅ All in the exe | ❌ | ❌ | ❌ |
| **Native look & own error page (no Edge “Aw, Snap” page)** | ✅ Native Rust/Direct2D shell | — | Edge page | — |
| **Popup ads, trackers, media, fast start** | ✅ | ⚠️ | ⚠️ | ⚠️ |

*No fake benchmark numbers: the Rusta numbers above were measured on the development machine; compare charts below for the full picture.*

---

## More screenshots

| Start page | VPN panel | Download manager |
|:--:|:--:|:--:|
| ![Rusta Start](assets/screenshots/rusta-start.png) | ![Rusta VPN](assets/screenshots/vpn-panel.png) | ![Download manager](assets/screenshots/download-manager.png) |

---

## Everything inside (the short version)

- **Real ad blocker, not a toy host list.** Brave’s `adblock-rust` engine with EasyList, EasyPrivacy, uBlock Origin filters and PersianBlocker; network blocking plus cosmetic hiding, scriptlets and procedural rules. One shield button toggles it.
- **Context menu that actually does things.** Right-click media to download it, take a visible or full-page screenshot, translate with Google Translate, share the link, copy addresses, or **Clone This Page / Clone This Website** into an offline-ready ZIP with rewritten assets and links.
- **Password manager without the cloud.** Save prompts appear only after a real login submit; passwords are encrypted with Windows DPAPI (never stored as plain text); later visits get a one-click autofill offer for the exact origin. Turn it off completely or wipe all saved passwords from Settings.
- **Private windows that are actually private.** Private tabs get the VPN too, but no search history, passwords, offers or VPN scores are written to disk. Context tools work with the password helper disabled.
- **Learned address-bar autocomplete.** Rusta learns the sites you actually visit and offers up to 3 neat suggestions under the address bar — type `you`, pick YouTube, done. Native typing is never interrupted; you can turn learning off or clear all history from Settings.
- **Pinned tabs, compact by design.** Pin a tab from its right-click menu; it shrinks into the corner as an icon. Real site favicons are fetched from WebView2, decoded from PNG/JPEG/ICO and masked into a 32px circular badge so nothing overflows; a letter badge is the fallback.
- **SOCKS proxy for the rest of your apps.** The VPN panel shows `SOCKS 127.0.0.1:10808` live. One click can share it on `0.0.0.0:10809` for other apps on your trusted LAN (no auth — use only on networks you trust).
- **Rusta error page.** No Microsoft Edge error screen. If a site cannot be reached, Rusta draws its own branded error card with a plain explanation and a **Try again** button.
- **One 37 MB exe.** No Electron, no installer, no background updater nag. Vazirmatn-friendly Persian content renders correctly, and the whole UI is a native Direct2D shell.

---

## Benchmarks (measured, not marketing)

| Scenario | Result |
|---|---|
| 100 Start tabs — Rusta host working set | **46 MB**, **0** WebView2 processes |
| 100 tabs + one live page — total process tree | **~0.41 GB** (host ~53 MB + WebView2 tree) |
| Cold start to interactive Start page | **~191 ms** |
| 104 MB OBS installer, process killed at 11.3 MB | Auto-resumed to completion after relaunch |
| Adblock compile | Background worker; serialized cache in `%LOCALAPPDATA%\RustaBrowser\filters\engine.bin` |

### Benchmark gallery

| | |
|:--:|:--:|
| ![Memory with 100 tabs](assets/bench/memory-100-tabs.svg) | ![RAM should not grow with tabs](assets/bench/memory-vs-tabs.svg) |
| ![Startup race](assets/bench/startup-race.svg) | ![Download resilience](assets/bench/download-resilience.svg) |

*Charts are generated from the measured scenarios above: memory with 100 tabs, flat RAM as tabs grow, cold-start time, and a resumable download surviving a kill and relaunch.*

Methodology: Windows Task Manager/Get-Process working sets on a clean profile. Re-measure on your own machine for comparable results. No benchmark is faked or normalized away.

---

## Free VPN — how it works and what it is not

1. Rusta reads public preview pages `https://t.me/s/<channel>` (no Telegram login, no API key) from **79 editable public channels** stored in `%LOCALAPPDATA%\RustaBrowser\vpn\channels.txt`; add/remove channels from the VPN panel via Notepad (one `@channel` per line).
2. Configs are parsed (VLESS/Reality/WS, Trojan, Shadowsocks; unsupported Hysteria2/TUIC/VMess are skipped), deduplicated, and TCP-tested in parallel (64 workers, 900 ms timeout). Every TCP-live server then gets a **real end-to-end probe through the VPN core** (`generate_204` over SOCKS), so dead credentials/transports are removed and the shown ping is real.
3. **Connect** launches the embedded [Xray-core](https://github.com/XTLS/Xray-core) 26.12.22 in browser-proxy mode. WebView2 always talks to Rusta’s local SOCKS5 router on `127.0.0.1:10808`; when disconnected the router forwards directly, when connected it chains through Xray (`127.0.0.1:11080`). Rust-side fetches (Telegram channels, cloning) use Xray’s local HTTP inbound while VPN is on.
4. **Get New Servers** fetches channels, tests, then connects the best server automatically. If Telegram is blocked directly, Rusta first tries up to **three previously saved working configs** as the bootstrap tunnel so it can fetch new channels through the VPN. If none work, it tells you to connect another free VPN / import a config first.
5. Scores (`success`, `fail`, real latency) persist and are shown in the list. If Xray exits unexpectedly, Rusta marks that server failed and switches to the next best automatically.
6. **Country labels:** country is resolved from the server IP using the bundled offline DB-IP Lite database (CC BY 4.0). Windows does not render flag emoji, so Rusta shows the accurate two-letter ISO code (e.g. `FR`, `DE`).
7. **Honest limits:** public community servers are run by strangers and can disappear; Rusta has no paid server and guarantees no uptime, but imposes no quota or account. Don’t log into sensitive accounts through random public servers. Turn off any other VPN/TUN for accurate latency tests.

---

## Known limitations (no sugar-coating)

- **WebView2 RAM floor:** a live Chromium page costs hundreds of MB. Rusta’s low-RAM promise is that **memory stays flat as you open more tabs**, not that a live page runs in 5 MB.
- **Cold restore reloads the page** (URL, title, scroll, forms, cookies, login state). A JS heap, SPA state and back-forward stack cannot survive without keeping a renderer alive.
- **Ad blocking is list-driven:** no per-site hard-coded patches. Some anti-adblock sites (e.g. sites that replace content when banners are hidden) may ask you to disable the blocker or clone the page.
- **Media downloads:** direct images/video/audio and blob links work; HLS/DASH/DRM streams (Netflix/Spotify etc.) are not decrypted — `.m3u8` saves the manifest as a fallback.
- **Clone limits:** page clones capture the rendered DOM and assets; JS-only SPA routes without links or sitemap may be missed. Website clone is capped (default 150 pages from the menu).
- **VPN protocols:** Xray handles VLESS (Reality/WS/TLS), Trojan and Shadowsocks; Hysteria2/TUIC/VMess are skipped. No whole-device TUN control in this build. LAN SOCKS sharing is unauthenticated and opt-in.
- **Password manager:** heuristic form detection; unusual flows may not prompt; vault is DPAPI-bound to the Windows user with no separate master password and no sync. Delete all works from Settings.
- **Tests:** 19 unit tests cover parser/journal/adblock/store/password/history logic; UI flows are verified manually. “Zero bugs forever” is not a claim any honest beta can make.

---

## Build from source

**Windows build:** [`RustaBrowser.exe`](https://github.com/mr-r0ot/Rusta-Browser/releases/latest/download/RustaBrowser.exe) — single exe; requires Microsoft Edge WebView2 Runtime (preinstalled on Windows 11/current Windows 10).

**Android build:** [`RustaBrowser-android-universal.apk`](https://github.com/mr-r0ot/Rusta-Browser/releases/latest/download/RustaBrowser-android-universal.apk) — universal APK for `arm64-v8a` and `x86_64`; full guide and phone gallery below.

Both binaries are built and published by the GitHub Actions release workflow for each `v*` tag; the local `Builds/` folder is not committed.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-windows.ps1
```

Android is no longer “not part of this build”: releases are built by GitHub Actions and published on the [Releases page](https://github.com/mr-r0ot/Rusta-Browser/releases). iOS/Linux/macOS ports remain planned.

---


## Android (universal APK)

<p align="center">
  <a href="https://github.com/mr-r0ot/Rusta-Browser/releases/latest/download/RustaBrowser-android-universal.apk">
    <img alt="Download Rusta Browser for Android" src="https://img.shields.io/badge/Download-Android%20APK%20v0.2.1-db6b43?style=for-the-badge&logo=android&logoColor=white">
  </a>
</p>
<p align="center"><sub>Android 8.0+ · arm64-v8a + x86_64 · 73.3 MB · <a href="https://github.com/mr-r0ot/Rusta-Browser/releases/latest/download/RustaBrowser-android-universal.apk">direct APK from the latest release</a> · verify <a href="https://github.com/mr-r0ot/Rusta-Browser/releases/latest/download/SHA256SUMS.txt"><code>SHA256SUMS.txt</code></a></sub></p>

Download the APK from the latest GitHub release, allow installation from this source, and open it. The APK is signed with Rusta’s release key, so Android may show the normal “unknown developer” warning. Every release is built on GitHub Actions from the source in this repository.

Android now has a native Rusta shell built specifically for phones:

- **Universal APK:** `RustaBrowser-android-universal.apk` from [Releases](https://github.com/mr-r0ot/Rusta-Browser/releases) — one file containing `arm64-v8a` and `x86_64` Xray cores (modern phones + emulators). 32-bit `armeabi-v7a` is not included by the upstream Xray Android build.
- **Same Rusta look, rebuilt for mobile:** compact top tabs with real favicons, a full-width address/search pill, thumb-friendly bottom bar (Back · Forward · Home · VPN · Downloads), and smooth fade/slide transitions. The tab strip swipes/flings horizontally when tabs overflow, and the bottom bar slides away while scrolling down and returns on scroll up.
- **Modern colorful menu:** a 3×3 bottom-sheet grid for New tab, Private, VPN, Downloads, Screenshot, Pin, Settings, Windows and Exit.
- **Safari-style persistent windows:** long-press any tab → **Move to window**. Each window keeps its own tabs, search and page sessions; Windows lists the Main window plus saved windows, focuses an already-open window instead of duplicating it, and closing a window cleans up only that window. Dialogs such as Settings stay scoped to the window that opened them.
- **Private windows:** fully purple-themed top/bottom chrome with a dedicated Private close pill. Private pages get VPN, but no history, passwords, offers or VPN scores are written; WebView data is isolated by a separate process/data directory and cleared on exit.
- **Built-in free VPN:** import `vless://`, `trojan://` or `ss://` configs (one per line) or fetch the public Telegram channels; Xray runs inside the app and only WebView traffic is proxied through it. The panel shows the local SOCKS endpoint and includes automatic failover to the next best server.
- **Ad blocking:** bundled 108k+ host rules extracted from the same EasyList/EasyPrivacy/uBO/PersianBlocker snapshots plus cosmetic hiding, toggled from the toolbar.
- **Password manager:** Android Keystore AES-GCM vault, save-on-submit prompt, exact-origin autofill offer, one-click disable and wipe all.
- **Default browser support:** first-run prompt plus Settings → **Default browser** requests Android’s browser role; Rusta declares normal `http`/`https` VIEW intents and can open links from other apps.
- **Downloads & screenshots:** every http(s)/blob download asks for confirmation first, shows filename/host/size, and appears in the in-app panel with live progress plus visible **Stop**, **Open** and **Delete** controls. HTTP(S) files use a built-in MediaStore downloader on Android 10+ (DownloadManager fallback on Android 8/9); screenshots/blobs use MediaStore.

### Phone gallery

<p align="center">
  <img src="assets/screenshots/android-home.webp" width="56%" alt="Rusta Android — clean start page with free VPN and search">
</p>

| Tabs & pages | Colorful menu | Private window |
|:--:|:--:|:--:|
| <img src="assets/screenshots/android-tabs.webp" width="250" alt="Rusta Android tabs and page"> | <img src="assets/screenshots/android-menu.webp" width="250" alt="Rusta Android colorful menu"> | <img src="assets/screenshots/android-private.webp" width="250" alt="Rusta Android private window"> |

| Free VPN | Downloads with Stop/Delete | Persistent windows |
|:--:|:--:|:--:|
| <img src="assets/screenshots/android-vpn.webp" width="250" alt="Rusta Android VPN panel"> | <img src="assets/screenshots/android-downloads.webp" width="250" alt="Rusta Android downloads panel"> | <img src="assets/screenshots/android-windows.webp" width="250" alt="Rusta Android windows manager"> |

**Android limitations, honestly:** no page/clone or translation context menu yet; adblock on Android is host-list + cosmetic CSS rather than the full uBO engine; system-wide device tunnelling is not included (only WebView traffic is tunnelled); the APK is signed with the local Rusta release key for sideloading. The desktop Windows app remains the feature-complete version.

Build:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-android.ps1
```

---

## Contributing, releases and security

- **Contributing:** build commands, tests, pull-request rules, and the release checklist are in [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/RELEASING.md](docs/RELEASING.md).
- **Releases:** official Windows/Android binaries are built by GitHub Actions from `v*` tags and attached to [GitHub Releases](https://github.com/mr-r0ot/Rusta-Browser/releases) with `SHA256SUMS.txt`.
- **Security:** please report vulnerabilities privately through [SECURITY.md](SECURITY.md) / GitHub Security Advisories, never in a public issue.
- **Changelog:** [CHANGELOG.md](CHANGELOG.md) · **Third-party notices:** [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

---

## Credits & licenses

- Rusta code: Apache License 2.0.
- [adblock-rust](https://github.com/brave/adblock-rust) (MPL-2.0); filter lists: EasyList/EasyPrivacy (CC BY-SA 3.0 / GPLv3), uBlock Origin filters (GPLv3), PersianBlocker (see list headers). Snapshots live in `assets/filters/`.
- [Xray-core](https://github.com/XTLS/Xray-core) v26.12.22 (MPL-2.0), embedded compressed and unpacked to `%LOCALAPPDATA%\RustaBrowser\vpn\xray.exe`.
- [DB-IP Lite](https://db-ip.com/) country database (CC BY 4.0) for offline IP → country lookup.

[GitHub repository](https://github.com/mr-r0ot/Rusta-Browser) · [Releases](https://github.com/mr-r0ot/Rusta-Browser/releases) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Persian README](README.fa.md) · [Apache-2.0 License](LICENSE)
