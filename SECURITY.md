# Security policy

## Reporting a vulnerability

Please [report vulnerabilities privately on GitHub](https://github.com/No-Half-Measures/Trellis/security/advisories/new).
Keep exploit details and private repository data out of public issues.

Include the Trellis version, Windows and Git versions, the expected and
observed behavior, and steps to reproduce the problem in a disposable
repository. Remove credentials, tokens, signing keys and private URLs.

## Supported versions

During the 1.0 preview, security fixes target the newest release candidate.
Once 1.0 ships, fixes will target the latest stable version.

## Verifying downloads

Use the [official releases](https://github.com/No-Half-Measures/Trellis/releases).
Compare the installer hash from `Get-FileHash .\Trellis_1.0.0-rc.1_x64-setup.exe`
with the matching entry in `SHA256SUMS`. If the hashes differ, do not run
the installer.

Trellis verifies in-app updates using its embedded public key. The preview
installer has no Windows publisher certificate.
