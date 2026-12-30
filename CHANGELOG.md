# Changelog

All notable changes are documented here. Release binaries are built by GitHub Actions from the tagged source.

## [0.2.1] - 2026-12-30

### Android

- Added a download confirmation screen with filename, host, and size before saving.
- Replaced the stalled dependency on Android DownloadManager for modern Android with a MediaStore-backed downloader (Android 10+), with a DownloadManager fallback on Android 8/9.
- Downloads now show live progress and visible **Stop / Remove / Open / Delete** actions; deleting asks for confirmation and removes the file.
- Settings and download dialogs are scoped to the window that opened them and close when leaving it.
- Windows now have a proper Main-window entry; selecting an already-open window focuses its task instead of creating a duplicate, and closing a window cleans up only that window.
- Address-bar suggestions appear only after real typing, never from focus or a newly loaded page.
- The bottom bar auto-hides while scrolling down and returns on scroll up, with the page inset adjusted.
- The tab strip now scrolls and flings horizontally when tabs overflow; tap, close, and long-press still work.
- Fixed a stale page-error race that could replace the newly selected tab's content.
- New phone gallery in the READMEs with framed WebP screenshots.

### Windows

- Version resource updated to 0.2.1.
- Release builds are tested and produced by GitHub Actions with the GNU target.

### Repository / CI

- Added `Build and test` and `Release` GitHub Actions workflows.
- Added `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, issue forms, pull-request template, release-note categories, and Dependabot.
- Signing, tag, and secret setup are documented in `docs/RELEASING.md`.
- Build outputs, keystores, and local signing properties are ignored by Git.

## [0.2.0] - 2026-12-29

- Android universal APK with tabs, private windows, VPN, adblock, password vault, downloads, screenshots, and default-browser support.
- Windows adblock, VPN, password manager, clone page/site, downloads, screenshots, context menu, and persistent windows.

[0.2.1]: https://github.com/mr-r0ot/Rusta-Browser/releases/tag/v0.2.1
[0.2.0]: https://github.com/mr-r0ot/Rusta-Browser/releases
