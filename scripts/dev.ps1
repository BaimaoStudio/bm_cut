param([switch]$Build,[switch]$Test,[switch]$Check,[switch]$Private)
. "$PSScriptRoot\env.ps1"
Set-Location $projectRoot
if ($Test) {
    pnpm test
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo test --manifest-path src-tauri/Cargo.toml
} elseif ($Check) {
    pnpm build
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo check --manifest-path src-tauri/Cargo.toml
} elseif ($Build -and $Private) {
    $privateFile = Join-Path $projectRoot 'config\shared-space.local.json'
    if (!(Test-Path -LiteralPath $privateFile)) { throw 'Missing private configuration' }
    $privateConfig = Get-Content -LiteralPath $privateFile -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($field in 'SPACE_IDENTITY','QINIU_ACCESS_KEY','QINIU_SECRET_KEY','QINIU_BUCKET','QINIU_DOMAIN','QINIU_ZONE','QINIU_UPLOAD_HOST') {
        if ([string]::IsNullOrWhiteSpace($privateConfig.$field)) { throw "Missing private setting $field" }
    }
    pnpm tauri build --config src-tauri/tauri.private.conf.json
} elseif ($Build) { pnpm tauri build } else { pnpm tauri dev }
exit $LASTEXITCODE
