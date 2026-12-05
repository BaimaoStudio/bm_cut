param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$project = Join-Path $repo 'android-overlay'
$destination = Join-Path $repo 'deliverables\android-overlay'
$gradleArgs = @('--console=plain', ':app:assembleDebug', ':app:lintDebug')
if ($Offline) { $gradleArgs = @('--offline') + $gradleArgs }

Push-Location $project
try {
    & '.\gradlew.bat' @gradleArgs
    if ($LASTEXITCODE -ne 0) { throw 'Android build or lint failed.' }
} finally { Pop-Location }

$sdkRoot = $env:ANDROID_SDK_ROOT
if (-not $sdkRoot) { $sdkRoot = $env:ANDROID_HOME }
if (-not $sdkRoot) { throw 'Set ANDROID_SDK_ROOT or ANDROID_HOME before building.' }
$buildTools = Get-ChildItem -LiteralPath (Join-Path $sdkRoot 'build-tools') -Directory |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+$' } |
    Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (-not $buildTools) { throw 'Android build tools were not found.' }
$apk = Join-Path $project 'app\build\outputs\apk\debug\app-debug.apk'
& (Join-Path $buildTools.FullName 'apksigner.bat') verify --verbose $apk
if ($LASTEXITCODE -ne 0) { throw 'APK signature verification failed.' }

New-Item -ItemType Directory -Force -Path $destination | Out-Null
$name = '随手台-悬浮测试-0.1.0.apk'
$delivery = Join-Path $destination $name
Copy-Item -LiteralPath $apk -Destination $delivery
$hash = (Get-FileHash -LiteralPath $delivery -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText((Join-Path $destination 'SHA256.txt'), "$hash  $name`n", [Text.UTF8Encoding]::new($false))
Write-Output "APK: $delivery"
Write-Output "SHA256: $hash"
