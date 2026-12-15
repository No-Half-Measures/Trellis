# Only run on a disposable Windows runner. This installs into the current user profile.
param(
    [string]$Tag = $env:GITHUB_REF_NAME,
    [string]$Previous,
    [switch]$TestUpdate
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use a fresh GitHub-hosted Windows runner.'
}
$destination = Join-Path $env:LOCALAPPDATA 'Trellis'
if (Test-Path $destination) { throw 'Expected a clean install.' }

function Install-Trellis([string]$ReleaseTag, [string[]]$Options) {
    $version = $ReleaseTag.TrimStart('v')
    $installer = Get-Item "target/release/bundle/nsis/Trellis_${version}_x64-setup.exe"
    $setup = Start-Process -FilePath $installer.FullName -ArgumentList $Options -WindowStyle Hidden -PassThru
    if (!$setup.WaitForExit(120000) -or $setup.ExitCode -ne 0) { throw "Installation failed for $version." }
    $actual = (Get-Item (Join-Path $destination 'trellis.exe')).VersionInfo.ProductVersion
    if ($actual -ne $version) { throw "Expected Trellis $version, found $actual." }
    Write-Output "Installed Trellis $actual."
}

function Test-TrellisLaunch([string]$Name) {
    $fixture = Join-Path $env:RUNNER_TEMP $Name
    git init -b main $fixture
    if ($LASTEXITCODE) { throw 'Could not create the test repository.' }
    git -C $fixture -c user.name=Tester -c user.email=test@example.com commit --allow-empty -m Initial
    if ($LASTEXITCODE) { throw 'Could not create a test commit.' }
    $app = Start-Process -FilePath (Join-Path $destination 'trellis.exe') -ArgumentList "`"$fixture`"" -PassThru
    try {
        $settings = Join-Path $env:APPDATA 'dev.trellis.app/settings.json'
        for ($i = 0; $i -lt 60; $i++) {
            if ($app.HasExited) { throw 'Trellis exited during startup.' }
            if (Test-Path $settings) {
                $data = Get-Content -Raw $settings | ConvertFrom-Json
                if ($data.recent.path -contains $fixture) {
                    Write-Output "Trellis opened $fixture."
                    return
                }
            }
            Start-Sleep -Seconds 1
        }
        throw 'The installed app never opened the repository.'
    } finally {
        if (!$app.HasExited) {
            $null = $app.CloseMainWindow()
            if (!$app.WaitForExit(15000)) { throw 'Trellis did not exit.' }
        }
    }
}

if (!$Previous) { $Previous = $Tag }
Install-Trellis $Previous @('/S')
Test-TrellisLaunch 'trellis-smoke'
if ($TestUpdate) {
    Install-Trellis $Tag @('/S', '/UPDATE')
    Test-TrellisLaunch 'trellis-after-update'
    $settings = Join-Path $env:APPDATA 'dev.trellis.app/settings.json'
    $data = Get-Content -Raw $settings | ConvertFrom-Json
    if ($data.recent.path -notcontains (Join-Path $env:RUNNER_TEMP 'trellis-smoke')) {
        throw 'The update lost the original recent repository.'
    }
}
