# Build the same allowlisted payload as the portable release. The hosted smoke test explicitly skips device provisioning.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$version = (Get-Content -Raw -LiteralPath 'release/upstream-assets.json' | ConvertFrom-Json).release
if ($version -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+-rc\.[0-9]+$') { throw 'Invalid version' }
$out = (Resolve-Path 'dist/windows-release').Path
$base = "joycon2-bridge-$version-windows-x64"
$zip = Join-Path $out "$base.zip"
$exe = Join-Path $out "$base-setup.exe"
$stage = (New-Item -ItemType Directory -Path 'dist/installer-payload').FullName
Expand-Archive -LiteralPath $zip -DestinationPath $stage
$manifest = Get-Content -Raw -LiteralPath (Join-Path $stage 'release-manifest.json') | ConvertFrom-Json -AsHashtable
if ($manifest.release -cne $version -or $manifest.source_commit -cne $env:GITHUB_SHA) { throw 'Wrong payload' }

function Test-BridgeFiles([string]$Root) {
    $expected = $manifest.files
    foreach ($name in $expected.Keys) {
        $file = Join-Path $Root $name
        if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected[$name].sha256) {
            throw "Changed or missing file $name"
        }
    }
}
Test-BridgeFiles $stage
$found = @(Get-ChildItem -LiteralPath $stage -Recurse -Force -File)
if ($found.Count -ne ($manifest.files.Count + 1)) { throw 'Unexpected staging files' }
$iscc = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'
if (!(Test-Path -LiteralPath $iscc)) { $iscc = (Get-Command ISCC.exe).Source }
$appHash = (Get-FileHash -LiteralPath (Join-Path $stage 'joycon2-bridge.exe') -Algorithm SHA256).Hash
$viiperHash = (Get-FileHash -LiteralPath (Join-Path $stage 'viiper.exe') -Algorithm SHA256).Hash
& $iscc "/DAppHash=$appHash" "/DViiperHash=$viiperHash" "/DBridgeVersion=$version" "/DDestination=$out" "/DPayload=$stage" 'release/bridge.iss'
if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $exe)) { throw 'Inno Setup failed' }

function Invoke-BridgeInstaller([string]$Program, [string[]]$Options) {
    Write-Output "Running $Program $Options"
    # Wait for descendants too. Inno's first phase exits before the second
    # phase deletes the uninstaller and finishes removing its directory.
    $process = Start-Process -FilePath $Program -ArgumentList $Options -PassThru -Wait
    if ($process.ExitCode -ne 0) { throw "Installer exit code $($process.ExitCode)" }
}
# Never exercise purge or system-wide uninstall on a developer profile.
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    Write-Output 'Installer built. Disposable hosted runner required for round trip.'
    if ($env:GITHUB_ACTIONS -eq 'true') { throw 'Expected a disposable GitHub-hosted runner' }
    return
}
$state = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'GoryoDog\JoyCon2Bridge\data'
if ((Test-Path -LiteralPath $state) -or (Test-Path -LiteralPath 'HKLM:\SOFTWARE\GoryoDog\JoyCon2Bridge\Bindings')) {
    throw 'Bridge state already exists. Refusing the cleanup fixture.'
}
# Use the exact pinned executable from the package with a synthetic USB/IP host.
$env:JC2_TEST_VIIPER = Join-Path $stage 'viiper.exe'
& cargo test --locked -p jc2-output --test viiper_protocol native_viiper_three_stream_smoke -- --ignored --exact
if ($LASTEXITCODE -ne 0) { throw 'Native VIIPER HID contract failed' }
Remove-Item Env:JC2_TEST_VIIPER
$target = Join-Path $env:RUNNER_TEMP "Bridge install $([guid]::NewGuid())"
$quiet = @('/VERYSILENT', '/NORESTART', '/SUPPRESSMSGBOXES', '/SP-')
Invoke-BridgeInstaller $exe ($quiet + @('/SKIPOUTPUT=1', "/DIR=`"$target`""))
Test-BridgeFiles $target
if ((Get-FileHash -LiteralPath (Join-Path $target 'release-manifest.json')).Hash -ne (Get-FileHash -LiteralPath (Join-Path $stage 'release-manifest.json')).Hash) { throw 'Wrong installed manifest' }
& node 'scripts/package-release-smoke.mjs' --app (Join-Path $target 'joycon2-bridge.exe')
if ($LASTEXITCODE -ne 0) { throw 'Installed CLI failed' }
$app = Join-Path $target 'joycon2-bridge.exe'
$registration = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{1AD80443-8EE2-4768-B349-56A1CC10666B}_is1'
function Invoke-RegisteredRemoval([string]$Case, [int]$Expected, [switch]$Purge) {
    $command = (Get-ItemProperty -LiteralPath $registration -Name UninstallString).UninstallString
    $program = $command.Trim('"')
    if ((Split-Path -Parent $program) -ine $target -or (Split-Path -Leaf $program) -notmatch '^unins[0-9]+\.exe$' -or !(Test-Path -LiteralPath $program -PathType Leaf)) {
        throw "Unexpected uninstall registration for $Case ($command)"
    }
    Write-Output "Installed Apps test $Case - $command"
    $log = Join-Path $env:RUNNER_TEMP "bridge-$Case.log"
    $options = $quiet + @('/LOG="' + $log + '"')
    if ($Purge) { $options += '/PURGEDATA=1' }
    $process = Start-Process -FilePath $program -ArgumentList $options -PassThru -Wait
    $lines = Get-Content -LiteralPath $log
    $lines | Select-String 'Bridge cleanup result' | ForEach-Object { Write-Output $_.Line }
    if (($process.ExitCode -eq 0) -ne ($Expected -eq 0) -or !($lines -match "Bridge cleanup result $Expected\s*$")) {
        $lines | Select-Object -Last 15 | Write-Output
        throw "Unexpected uninstall result for $Case ($($process.ExitCode))"
    }
    if ($Expected -ne 0) {
        if (!(Test-Path -LiteralPath $program)) { throw 'Lost the uninstaller after a blocked attempt' }
        return
    }
    for ($attempt = 0; $attempt -lt 100; $attempt++) {
        if (!(Test-Path -LiteralPath $program) -and !(Test-Path -LiteralPath $registration)) { return }
        Start-Sleep -Milliseconds 100
    }
    throw "Uninstaller still registered or present after $Case"
}
Invoke-BridgeInstaller $app @('init-config')
$config = Join-Path $state 'config.json'
$before = (Get-FileHash -LiteralPath $config).Hash
$other = Join-Path $state 'unrelated.txt'
Set-Content -LiteralPath $other -Value 'preserve'
# A damaged ledger must abort before any file deletion, even on a purge request.
$ledger = Join-Path $state 'driver-ledger.json'
Set-Content -LiteralPath $ledger -Value 'invalid-ledger'
Invoke-RegisteredRemoval -Case 'blocked' -Expected 11 -Purge
Test-BridgeFiles $target
if (!(Test-Path -LiteralPath $ledger) -or (Get-FileHash -LiteralPath $config).Hash -ne $before) { throw 'Recovery state lost' }
Remove-Item -LiteralPath $ledger
Invoke-RegisteredRemoval -Case 'retain' -Expected 0
if ((Get-FileHash -LiteralPath $config).Hash -ne $before) { throw 'Default uninstall changed settings' }
if (Test-Path -LiteralPath $app) { throw 'Default uninstall left the executable' }
Invoke-BridgeInstaller $exe ($quiet + @('/SKIPOUTPUT=1', "/DIR=`"$target`""))
Test-BridgeFiles $target
Invoke-RegisteredRemoval -Case 'purge' -Expected 0 -Purge
if ((Test-Path -LiteralPath $config) -or (Get-Content -LiteralPath $other) -ne 'preserve') { throw 'Unexpected purge scope' }
Write-Output 'Blocked removal, default retention, reinstall and selective purge passed.'
foreach ($name in $manifest.files.Keys) {
    if (Test-Path -LiteralPath (Join-Path $target $name)) { throw "Uninstall left $name" }
}
@($exe, $zip) | ForEach-Object {
    $hash = (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $([IO.Path]::GetFileName($_))"
} | Set-Content -LiteralPath (Join-Path $out 'SHA256SUMS') -Encoding ascii
Write-Output 'Installer round trip passed. No driver installation was requested.'
