param(
  [string]$Root = (Split-Path -Parent $PSScriptRoot),
  [string]$Sdk = $(if ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT } elseif ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\sdk" }),
  [string]$Jdk = $(if ($env:JAVA_HOME) { $env:JAVA_HOME } else { (Get-ChildItem "$env:LOCALAPPDATA\Android\tools\jdk17" -Directory | Select-Object -First 1 -ExpandProperty FullName) }),
  [string]$Tools = "$env:LOCALAPPDATA\Android\tools",
  [string]$WebkitJar = "",
  [string]$AnnotationJar = "",
  [string]$VersionName = $(if ($env:RUSTA_VERSION_NAME) { $env:RUSTA_VERSION_NAME } else { "0.2.1" }),
  [int]$VersionCode = $(if ($env:RUSTA_VERSION_CODE) { [int]$env:RUSTA_VERSION_CODE } else { 201 }),
  [string]$Keystore = "",
  [string]$KsAlias = $(if ($env:RUSTA_KEY_ALIAS) { $env:RUSTA_KEY_ALIAS } else { "rusta" }),
  [string]$OutDir = ""
)
$ErrorActionPreference = "Stop"

$bt = Join-Path $Sdk "build-tools\35.0.0"
$adbJar = Join-Path $Sdk "platforms\android-35\android.jar"
$build = Join-Path $Root "android\build"
if (-not (Test-Path (Join-Path $bt "aapt2.exe"))) { throw "Android build-tools 35.0.0 not found in $bt" }
if (-not (Test-Path $adbJar)) { throw "Android platform 35 android.jar not found in $adbJar" }

if (-not $WebkitJar) {
  $localWebkit = Join-Path $Root "android\libs\androidx-webkit.jar"
  if (Test-Path $localWebkit) { $WebkitJar = $localWebkit }
  else { $WebkitJar = Join-Path $Tools "webkit\classes.jar" }
}
if (-not $AnnotationJar) {
  $localAnnotation = Join-Path $Root "android\libs\annotation.jar"
  if (Test-Path $localAnnotation) { $AnnotationJar = $localAnnotation }
  else { $AnnotationJar = Join-Path $Tools "annotation.jar" }
}
if (-not (Test-Path $WebkitJar)) { throw "androidx.webkit classes.jar not found at $WebkitJar" }
if (-not (Test-Path $AnnotationJar)) { throw "androidx.annotation jar not found at $AnnotationJar" }

if (-not $Keystore) { $Keystore = Join-Path $Root "android\rusta-release.jks" }
$propertiesFile = Join-Path $Root "android\keystore.properties"
if (Test-Path $propertiesFile) {
  foreach ($line in Get-Content $propertiesFile) {
    if ($line -match '^\s*storePassword\s*=\s*(.+)\s*$') { if (-not $env:RUSTA_KS_PASS) { $env:RUSTA_KS_PASS = $matches[1].Trim() } }
    if ($line -match '^\s*keyPassword\s*=\s*(.+)\s*$') { if (-not $env:RUSTA_KEY_PASS) { $env:RUSTA_KEY_PASS = $matches[1].Trim() } }
    if ($line -match '^\s*keyAlias\s*=\s*(.+)\s*$') { $KsAlias = $matches[1].Trim() }
  }
}
if (-not (Test-Path $Keystore)) { throw "Signing keystore not found at $Keystore. Set -Keystore or add android/keystore.properties." }
if (-not $env:RUSTA_KS_PASS) { throw "RUSTA_KS_PASS is empty. Set it in the environment or android/keystore.properties." }
if (-not $env:RUSTA_KEY_PASS) { $env:RUSTA_KEY_PASS = $env:RUSTA_KS_PASS }

New-Item -ItemType Directory -Force -Path (Join-Path $build "gen"), (Join-Path $build "classes"), (Join-Path $build "dex") | Out-Null
Remove-Item -Recurse -Force (Join-Path $build "gen\*"), (Join-Path $build "classes\*"), (Join-Path $build "dex\*") -ErrorAction SilentlyContinue
$env:PATH = "$Jdk\bin;$bt;$env:PATH"

& (Join-Path $bt "aapt2.exe") compile --dir (Join-Path $Root "android\res") -o (Join-Path $build "res.zip")
if ($LASTEXITCODE -ne 0) { throw "aapt2 compile failed" }
& (Join-Path $bt "aapt2.exe") link -o (Join-Path $build "base.apk") -I $adbJar --manifest (Join-Path $Root "android\AndroidManifest.xml") --java (Join-Path $build "gen") --min-sdk-version 26 --target-sdk-version 34 --version-code $VersionCode --version-name $VersionName -A (Join-Path $Root "android\assets") (Join-Path $build "res.zip") --auto-add-overlay
if ($LASTEXITCODE -ne 0) { throw "aapt2 link failed" }

$cp = "$adbJar;$WebkitJar;$AnnotationJar"
$files = @(Get-ChildItem (Join-Path $Root "android\src\com\rusta\browser\*.java") | ForEach-Object { $_.FullName })
$files += (Join-Path $build "gen\com\rusta\browser\R.java")
& (Join-Path $Jdk "bin\javac.exe") -source 8 -target 8 -Xlint:-options -encoding UTF-8 -cp $cp -d (Join-Path $build "classes") @files
if ($LASTEXITCODE -ne 0) { throw "javac failed" }
& (Join-Path $Jdk "bin\jar.exe") cf (Join-Path $build "app-classes.jar") -C (Join-Path $build "classes") .
if ($LASTEXITCODE -ne 0) { throw "jar failed" }
& (Join-Path $bt "d8.bat") --lib $adbJar --min-api 26 --output (Join-Path $build "dex") (Join-Path $build "app-classes.jar") $WebkitJar $AnnotationJar
if ($LASTEXITCODE -ne 0) { throw "d8 failed" }
python (Join-Path $Root "scripts\package_android.py")
if ($LASTEXITCODE -ne 0) { throw "APK packaging failed" }

& (Join-Path $bt "zipalign.exe") -f -p 4 (Join-Path $build "unsigned-unaligned.apk") (Join-Path $build "unsigned-aligned.apk")
if ($LASTEXITCODE -ne 0) { throw "zipalign failed" }
$apk = Join-Path $build "RustaBrowser-android-universal.apk"
& (Join-Path $bt "apksigner.bat") sign --ks $Keystore --ks-pass env:RUSTA_KS_PASS --key-pass env:RUSTA_KEY_PASS --ks-key-alias $KsAlias --out $apk (Join-Path $build "unsigned-aligned.apk")
if ($LASTEXITCODE -ne 0) { throw "apksigner failed" }

if ($OutDir) {
  New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
  Copy-Item -Force -LiteralPath $apk -Destination (Join-Path $OutDir "RustaBrowser-android-universal.apk")
  $apk = Join-Path $OutDir "RustaBrowser-android-universal.apk"
}
$item = Get-Item -LiteralPath $apk
$hash = (Get-FileHash -LiteralPath $apk -Algorithm SHA256).Hash
Write-Output ("Built APK: {0} ({1:N0} bytes) version {2} ({3}) sha256={4}" -f $apk, $item.Length, $VersionName, $VersionCode, $hash)
