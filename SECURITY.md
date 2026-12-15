# Security policy

## Reporting a vulnerability

Please [report vulnerabilities privately on GitHub](https://github.com/No-Half-Measures/Trellis/security/advisories/new).
Keep exploit details and private repository data out of public issues.

Include the Trellis version, Windows and Git versions, the expected and
observed behavior, and steps to reproduce the problem in a disposable
repository. Remove credentials, tokens, signing keys and private URLs.

## Supported versions

Security fixes target the latest stable release. Please update to the
latest version before reporting a problem if you can do so safely.

## Verifying downloads

Use the [official releases](https://github.com/No-Half-Measures/Trellis/releases).
Compare the installer hash from `Get-FileHash .\Trellis_1.0.0_x64-setup.exe`
with the matching entry in `SHA256SUMS`. If the hashes differ, do not run
the installer.

Trellis verifies in-app updates using its embedded public key. The installer
has no Windows publisher certificate.
