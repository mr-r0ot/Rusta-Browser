# Releasing Rusta Browser

Official Windows and Android binaries are built **only by GitHub Actions** on a `v*` tag. Do not commit `Builds/`, APKs, exes, keystores, or signing passwords.

## Workflows

| Workflow | Trigger | What it does |
|---|---|---|
| `Build and test` (`.github/workflows/ci.yml`) | pushes to `main`, pull requests, manual | Rust tests, Windows exe build, Android APK build with a disposable CI key, artifact upload |
| `Release` (`.github/workflows/release.yml`) | tags matching `v*` | Rust tests, version-stamped Windows exe, signed universal APK, `SHA256SUMS.txt`, GitHub Release with assets |

The release workflow publishes these exact asset names. README download buttons rely on them:

- `RustaBrowser.exe`
- `RustaBrowser-android-universal.apk`
- `SHA256SUMS.txt`

GitHub also generates source archives automatically.

## One-time signing setup

Create a release keystore once; keep it offline and back it up. Losing it means future APKs cannot update installed copies signed by the old key.

```powershell
keytool -genkeypair -keystore android/rusta-release.jks -storetype PKCS12 `
  -alias rusta -keyalg RSA -keysize 4096 -validity 10000 `
  -dname "CN=Rusta Browser, O=mr-r0ot" -storepass "CHANGE_ME" -keypass "CHANGE_ME"
```

Add these repository secrets under **Settings → Secrets and variables → Actions**:

| Secret | Value |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | Base64 of `android/rusta-release.jks` |
| `ANDROID_KEYSTORE_PASSWORD` | Keystore/store password |
| `ANDROID_KEY_PASSWORD` | Key password |
| `ANDROID_KEY_ALIAS` | Key alias, e.g. `rusta` |

PowerShell one-liner for the Base64 value:

```powershell
[Convert]::ToBase64String([IO.File]::ReadAllBytes("android/rusta-release.jks")) | Set-Clipboard
```

For local signed builds, copy `android/keystore.properties.example` to `android/keystore.properties` and fill it in. That file and `android/rusta-release.jks` are ignored by Git. CI does not use `keystore.properties`.

## Release checklist

1. Update the version in `README.md`, `README.fa.md`, `assets/rusta.rc`, `scripts/build-android.ps1` defaults, and `CHANGELOG.md` as needed.
2. Run `powershell -ExecutionPolicy Bypass -File scripts/test-windows.ps1 -Target x86_64-pc-windows-gnu` on Windows and smoke-test Android on a phone.
3. Confirm `git status` contains no `Builds/`, `target/`, `android/build/`, keystore, or local property files.
4. Merge to `main` and wait for the `Build and test` workflow to pass.
5. Create and push an annotated tag:

   ```powershell
   git tag -a v0.2.1 -m "Rusta Browser 0.2.1"
   git push origin v0.2.1
   ```

6. The `Release` workflow stamps the Windows resource version from the tag, builds both artifacts, verifies the APK signature, creates the GitHub Release, and uploads the assets.
7. Open the release page, confirm the assets and `SHA256SUMS.txt`, and check the generated source archives.
8. Spot-check the download buttons in both READMEs (they point at `releases/latest/download/<asset>`).

If a workflow fails, fix the cause and push a **new tag** (for example `v0.2.2`). Do not silently replace release assets after users have downloaded them; publish a new patch release.

## Secrets and permissions

- `Release` needs `contents: write` (set in the workflow) and uses the automatic `GITHUB_TOKEN`; no personal token is required.
- The Android job fails early with a clear message if any signing secret is missing.
- PR builds never receive release secrets; they use a disposable CI-only keystore.
- Optional repository settings: enable **Private vulnerability reporting** (see `SECURITY.md`), Dependabot alerts, secret scanning, and branch protection requiring the `Build and test` workflow.

## Verification

```powershell
# APK
& "$env:ANDROID_SDK_ROOT\build-tools\35.0.0\apksigner.bat" verify --verbose RustaBrowser-android-universal.apk

# Checksums
Get-FileHash RustaBrowser.exe, RustaBrowser-android-universal.apk -Algorithm SHA256
Get-Content SHA256SUMS.txt
```

Windows binaries are currently unsigned; antivirus/SmartScreen reputation is separate from the GitHub build provenance. Android APKs are signed with the project release key.

## Local release builds

Windows:

```powershell
rustup target add x86_64-pc-windows-gnu
powershell -ExecutionPolicy Bypass -File scripts/build-windows.ps1 -Target x86_64-pc-windows-gnu
```

Android:

```powershell
$env:RUSTA_KS_PASS = "…"
$env:RUSTA_KEY_PASS = "…"
powershell -ExecutionPolicy Bypass -File scripts/build-android.ps1 `
  -VersionName "0.2.1" -VersionCode 201 -OutDir "Builds/Android"
```

Local outputs are ignored by Git and are **not** the official release artifacts; only the GitHub Actions assets are.
