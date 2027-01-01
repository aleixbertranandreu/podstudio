# Releasing PodStudio

1. Set the version in `apps/desktop/package.json`, `apps/desktop/src-tauri/Cargo.toml`,
   `apps/desktop/src-tauri/tauri.conf.json` and the workspace `Cargo.toml`.
2. Try the build with real headphones: all noise control modes, a setting, taking a bud
   out, the microphone test, disconnecting and reconnecting.
3. Tag the commit and push the tag:

   ```sh
   git tag v2.0.0
   git push origin v2.0.0
   ```

4. `.github/workflows/release.yml` builds the installers (AppImage, `.deb`, `.rpm`, MSI,
   NSIS) and the `podstudio` CLI, and attaches them to a **draft** release. Check it,
   write the notes and publish it.
5. Update the version in the install commands of `README.md` and `site/index.html`. The app tells
   people about the new version by itself, from the moment the release is published.

## Windows

The Windows build is a beta and its installer isn't signed, so SmartScreen warns about
it. Say so in the release notes. Signing needs a certificate; Tauri can use one through
`bundle.windows.signCommand`.

Don't ship the optional parts, `drivers/windows-kmdf` and `drivers/windows-apo`: they're only in
the test installer that CI makes, and the sound component not even there (`packaging/windows`). Windows only loads kernel drivers signed
by Microsoft, which takes an EV certificate and a Partner Center hardware account. Unsigned,
it needs Test Mode with Secure Boot off, which weakens the whole computer.

## Linux packages

| Channel | Notes |
| --- | --- |
| **AUR** | `packaging/aur` has the `podstudio-bin` package. Update `pkgver` and the checksums, run `makepkg --printsrcinfo > .SRCINFO` and push both files to the AUR. |
| **Nix** | `flake.nix` builds what is in the repository, with the versions in the lock files. Nothing to update, but build it before a release: CI does not. |
| **Flathub** | Needs `--allow=bluetooth`, `--system-talk-name=org.bluez`, `--socket=pulseaudio` and `--talk-name=org.freedesktop.Notifications`. Raw L2CAP sockets may need `--share=network`, and the equalizer starts its own `pipewire` process. Test both in the sandbox first. |
