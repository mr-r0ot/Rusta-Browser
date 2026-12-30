## Summary

<!-- What changed, and why? Link the issue if there is one. -->

## Platform

- [ ] Windows
- [ ] Android
- [ ] Release / CI / docs

## Testing

<!-- Commands run, devices used, and manual checks. Screenshots help for UI changes. -->

- [ ] `powershell -File scripts/test-windows.ps1` (Windows changes)
- [ ] Manual smoke test on the affected platform
- [ ] Android fresh-install or upgrade test (if storage/UI/signing changed)

## Checklist

- [ ] I did not commit `Builds/`, `target/`, `android/build/`, a keystore, or `android/keystore.properties`.
- [ ] No secrets, tokens, private browsing data, passwords, VPN configs, or personal files are included.
- [ ] I updated docs (`README.md` / `README.fa.md`, `CHANGELOG.md`) where needed.
- [ ] The change keeps Windows and Android limitations honest.
- [ ] Security-sensitive changes are described without publishing an exploit before a fix.

## Release impact

<!-- Does this need a new tag? Any asset names, signing, or workflow changes? -->
