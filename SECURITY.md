# Security policy

## Supported versions

Security fixes are provided for the latest published release on the `main` branch. Older tagged builds may be refused if the fix requires a breaking change.

| Version | Supported |
|---|---|
| Latest release (`v0.2.x` and newer) | Yes |
| Older local/dev builds | Best effort only |
| Unmodified upstream WebView2 / Xray / Android WebView | Report upstream first |

## Reporting a vulnerability

**Please do not open a public issue, discussion, or pull request for a security problem.**

Use GitHub's private vulnerability reporting:

1. Open <https://github.com/mr-r0ot/Rusta-Browser/security/advisories/new>.
2. Include the affected version/tag, platform (Windows or Android + OS version), a minimal reproduction, impact, and any suggested fix.
3. Remove passwords, cookies, VPN configs, tokens, private browsing data, and personal files from the report. Use synthetic test data.

If GitHub private reporting is unavailable, contact the maintainer through the repository profile and ask for a private channel. Do not disclose details publicly before a fix and coordinated disclosure date are agreed.

## What is in scope

- Windows shell, WebView2 integration, proxy/VPN routing, downloads, password vault, adblock bridge, update/build scripts.
- Android shell, WebView proxy/VPN, downloader, password vault, adblock host list, release signing and CI workflows.
- Release supply chain: GitHub Actions workflows, release assets, checksums, and signing configuration.
- Privacy bugs that expose browsing history, cookies, passwords, VPN configurations, or private-window data.

## Out of scope

- The security or uptime of public/free VPN servers and Telegram channels. These are third-party community services.
- Vulnerabilities in unmodified upstream projects (Xray-core, Chromium/WebView, WebView2, AndroidX). Report those upstream; Rusta will still update its dependency when a fixed build is available.
- Resource-exhaustion proofs against a local app that require an already-compromised device.
- Social engineering, phishing pages, or denial of service against third-party servers.
- Reports that only say “the site is blocked” without a security impact; use a normal bug report with the URL and network context.

## Response targets

- Acknowledge a complete report within **3 business days**.
- Triage and confirm impact within **7 days** where possible.
- Aim to ship a fix within **30 days** for high-severity issues; coordinate a disclosure date for slower fixes.
- Credit reporters in the advisory if they want credit.

## Safe harbour

Good-faith research that follows this policy will not be treated as hostile. Do not access other users' data, do not disrupt the service, and do not retain or publish secrets beyond what is needed to demonstrate the issue. Stop testing and report immediately if you encounter real user data.

## Release integrity

- Official binaries are built by GitHub Actions from the tagged commit and attached to GitHub Releases.
- The release includes `SHA256SUMS.txt`; verify it before installing.
- The Android APK is signed with the project's release key. The Windows exe is currently unsigned; SmartScreen reputation is separate from source integrity.
- Source archives are generated automatically by GitHub for each release. The repository does not ship local `Builds/` binaries.

## Bounties

There is currently no paid bug bounty. Responsible reports are still valued and credited.
