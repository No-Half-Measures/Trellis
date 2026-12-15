# Only run on a disposable Windows runner. This installs into the current user profile.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use a fresh GitHub-hosted Windows runner.'
}
$version = $env:GITHUB_REF_NAME.TrimStart('v')
$installer = Get-Item "target/release/bundle/nsis/Trellis_${version}_x64-setup.exe"
$destination = Join-Path $env:LOCALAPPDATA 'Trellis'
if (Test-Path $destination) { throw 'Expected a clean install.' }
$setup = Start-Process -FilePath $installer.FullName -ArgumentList '/S' -WindowStyle Hidden -PassThru
if (!$setup.WaitForExit(120000) -or $setup.ExitCode -ne 0) { throw 'Installation failed.' }

$fixture = Join-Path $env:RUNNER_TEMP 'trellis-smoke'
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
                Write-Output "Trellis $version opened the test repository."
                return
            }
        }
        Start-Sleep -Seconds 1
    }
    throw 'The installed app never opened the repository.'
} finally {
    if (!$app.HasExited) { $null = $app.CloseMainWindow() }
}
