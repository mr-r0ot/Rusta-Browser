# Contributing to Rusta Browser

Thanks for helping. Rusta has two frontends that share the same product rules:

- **Windows:** native Rust + Direct2D shell in `src/`, WebView2 for pages.
- **Android:** Java shell in `android/src/`, Android WebView for pages.

Please keep changes focused, test them, and avoid committing generated binaries or secrets.

## Before you start

- Search existing issues and pull requests first.
- For a large feature or architecture change, open a design issue before writing the patch.
- Security problems must **not** be reported in a public issue. Follow [SECURITY.md](SECURITY.md).
- By contributing, you agree that your contribution is licensed under the project's [Apache License 2.0](LICENSE).

## Development setup

### Windows

Requirements:

- Windows 10/11 x64
- Rust stable with the GNU target (the release build uses `x86_64-pc-windows-gnu`)
- MinGW-w64 / MSYS2 for `gcc`, `windres`, and the GNU linker
- Microsoft Edge WebView2 Runtime (already present on current Windows installations)

```powershell
rustup target add x86_64-pc-windows-gnu
powershell -ExecutionPolicy Bypass -File scripts/build-windows.ps1 -Target x86_64-pc-windows-gnu
```

The exe is written to `Builds/Windows/RustaBrowser.exe`. Run the unit tests with:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/test-windows.ps1 -Target x86_64-pc-windows-gnu
```

The helper adds the target's self-contained MinGW/DLL-tool directory to `PATH`, which a plain `cargo test` may miss on Windows.

### Android

Requirements:

- JDK 17
- Android SDK platform 35 and build-tools 35.0.0
- Python 3 (used by `scripts/package_android.py`)
- A release keystore, **never committed**

```powershell
Copy-Item android/keystore.properties.example android/keystore.properties
# Fill in storePassword, keyPassword, and keyAlias.
powershell -ExecutionPolicy Bypass -File scripts/build-android.ps1
```

The APK is written to `android/build/RustaBrowser-android-universal.apk` (and optionally copied to `-OutDir`).

Android CI uses a disposable signing key for pull requests. Real releases read the signing key from GitHub Secrets, documented in [docs/RELEASING.md](docs/RELEASING.md).

## What to test

At minimum:

- `cargo test --locked --lib` on Windows.
- A quick manual smoke test of the area you changed.
- Android: fresh install on a phone/emulator, plus an in-place upgrade if you changed storage, signing, or first-run behavior.
- UI changes: include before/after screenshots or a short screen recording in the pull request.

Do not include private browsing history, saved passwords, VPN configs, Telegram tokens, or personal data in screenshots or logs.

## Pull requests

- Keep the change small and explain **why**, not only **what**.
- Update `README.md` / `README.fa.md` and `CHANGELOG.md` when behavior or the download surface changes.
- Add tests when the change touches parsing, storage, security, release scripts, or build logic.
- Confirm that `Builds/`, `target/`, `android/build/`, keystores, and `android/keystore.properties` are not staged.
- Fill in the pull request template.

## Releases

Releases are built by GitHub Actions, not on a maintainer's laptop:

1. Merge the release-ready changes to `main`.
2. Push a semantic tag such as `v0.2.1`.
3. The `Release` workflow runs the Rust tests, builds the Windows exe and the signed universal APK, generates `SHA256SUMS.txt`, creates a GitHub Release, and uploads the assets.
4. GitHub also attaches the automatically generated source archives.

Only the workflow creates release binaries. Do not commit `Builds/` or APKs to the repository.

Full secret setup and release checklist: [docs/RELEASING.md](docs/RELEASING.md).

## Code style

- Match the surrounding code and existing naming conventions.
- Prefer small, readable functions over clever abstractions.
- Do not add a dependency unless the benefit is clear and the license is compatible.
- Do not add secrets, local paths, personal data, or machine-specific settings.
- Keep the Windows and Android feature lists honest; document limitations instead of hiding them.

## Need help?

Open a discussion/issue for product questions, or use the security advisory flow for anything sensitive. Be kind and specific.
