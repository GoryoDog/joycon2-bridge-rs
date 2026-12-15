# Build the same allowlisted payload as the portable release. No device setup.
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
& $iscc "/DBridgeVersion=$version" "/DDestination=$out" "/DPayload=$stage" 'release/bridge.iss'
if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $exe)) { throw 'Inno Setup failed' }

function Invoke-BridgeInstaller([string]$Program, [string[]]$Options) {
    $process = Start-Process -FilePath $Program -ArgumentList $Options -PassThru
    if (!$process.WaitForExit(120000)) { throw 'Installer timeout' }
    if ($process.ExitCode -ne 0) { throw "Installer exit code $($process.ExitCode)" }
}
$target = Join-Path $env:RUNNER_TEMP "Bridge install $([guid]::NewGuid())"
$quiet = @('/VERYSILENT', '/NORESTART', '/SUPPRESSMSGBOXES', '/SP-')
Invoke-BridgeInstaller $exe ($quiet + @("/DIR=`"$target`""))
Test-BridgeFiles $target
if ((Get-FileHash -LiteralPath (Join-Path $target 'release-manifest.json')).Hash -ne (Get-FileHash -LiteralPath (Join-Path $stage 'release-manifest.json')).Hash) { throw 'Wrong installed manifest' }
& node 'scripts/package-release-smoke.mjs' --app (Join-Path $target 'joycon2-bridge.exe')
if ($LASTEXITCODE -ne 0) { throw 'Installed CLI failed' }
Invoke-BridgeInstaller (Join-Path $target 'unins000.exe') $quiet
foreach ($name in $manifest.files.Keys) {
    if (Test-Path -LiteralPath (Join-Path $target $name)) { throw "Uninstall left $name" }
}
@($exe, $zip) | ForEach-Object {
    $hash = (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $([IO.Path]::GetFileName($_))"
} | Set-Content -LiteralPath (Join-Path $out 'SHA256SUMS') -Encoding ascii
Write-Output 'Installer round trip passed. No driver installation was requested.'
