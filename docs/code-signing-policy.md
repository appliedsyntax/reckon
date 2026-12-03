# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io),
certificate by [SignPath Foundation](https://signpath.org).

## What is signed

The Windows release files:

- `Reckon.exe`, the desktop app
- `bin\reckon.exe`, the command-line tool
- `Reckon-<version>-windows-x64-setup.exe`, the installer

The macOS, Linux, iOS and Android packages are not covered by this policy.

## How signed files are made

Every signed file is built from this public repository by the
[release workflow](../.github/workflows/release.yml) on GitHub-hosted
runners, from a version tag (`v*`). Nothing built on a personal computer is
signed. The workflow sends the unsigned files to SignPath, which signs them
only after an approver accepts the request by hand. Every release is
approved on its own.

The signed files carry the product name **Reckon** and the release's
version number.

## Team roles

- **Committers and reviewers:** [appbytes](https://github.com/appbytes)
  and [mathwords](https://github.com/mathwords), the people with write
  access to this repository. Changes proposed by anyone else (pull
  requests) are reviewed by one of them before they are merged.
- **Approvers:** the owners of the
  [Applied Syntax organization](https://github.com/appliedsyntax):
  [appbytes](https://github.com/appbytes) and
  [mathwords](https://github.com/mathwords).

Everyone in these roles uses multi-factor authentication on GitHub and on
SignPath.

## Privacy

Reckon collects no personal data. It downloads exchange rates and checks for
updates, and both can be turned off in Settings. The details, and the
policies of the services involved, are in the
[privacy policy](../PRIVACY.md).

## Reporting a problem

If you believe a signed Reckon file is malicious or was not built from this
repository, write to help@appliedsyntax.io or
[open an issue](https://github.com/appliedsyntax/reckon/issues).
