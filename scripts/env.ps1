$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if (Test-Path -LiteralPath $cargoBin) { $env:PATH = "$cargoBin;$env:PATH" }
$localNode = Join-Path $projectRoot '.tools\node'
$localPnpm = Join-Path $projectRoot '.tools\pnpm\node_modules\.bin'
if (Test-Path -LiteralPath "$localPnpm\pnpm.cmd") { $env:PATH = "$localPnpm;$env:PATH" }
if (Test-Path -LiteralPath $localNode) {
    $nodeDirectory = Get-ChildItem -LiteralPath $localNode -Directory -Filter 'node-*-win-x64' | Select-Object -First 1 -ExpandProperty FullName
    if ($nodeDirectory) { $env:PATH = "$nodeDirectory;$env:PATH" }
}
$portable = Join-Path $projectRoot '.tools\msvc'
if (Test-Path -LiteralPath "$portable\Windows Kits\10\Lib") {
    $vc = Get-ChildItem -LiteralPath "$portable\VC\Tools\MSVC" -Directory | Sort-Object Name -Descending | Select-Object -First 1
    $sdk = Get-ChildItem -LiteralPath "$portable\Windows Kits\10\Lib" -Directory | Sort-Object Name -Descending | Select-Object -First 1
    $env:PATH = "$($vc.FullName)\bin\Hostx64\x64;$portable\Windows Kits\10\bin\$($sdk.Name)\x64;$env:PATH"
    $env:INCLUDE = "$($vc.FullName)\include;$portable\Windows Kits\10\Include\$($sdk.Name)\ucrt;$portable\Windows Kits\10\Include\$($sdk.Name)\shared;$portable\Windows Kits\10\Include\$($sdk.Name)\um;$portable\Windows Kits\10\Include\$($sdk.Name)\winrt"
    $env:LIB = "$($vc.FullName)\lib\x64;$portable\Windows Kits\10\Lib\$($sdk.Name)\ucrt\x64;$portable\Windows Kits\10\Lib\$($sdk.Name)\um\x64"
    $env:VCToolsInstallDir = "$($vc.FullName)\"
    $env:WindowsSdkDir = "$portable\Windows Kits\10\"
    $env:WindowsSDKVersion = "$($sdk.Name)\"
    $env:VSCMD_ARG_HOST_ARCH = 'x64'
    $env:VSCMD_ARG_TGT_ARCH = 'x64'
}
