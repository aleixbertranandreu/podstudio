# Releasing PodStudio

## Cutting a release

1. Bump the version in `apps/desktop/package.json`, `apps/desktop/src-tauri/Cargo.toml`,
   `apps/desktop/src-tauri/tauri.conf.json` and the workspace `Cargo.toml`.
2. Tag the commit and push the tag:

   ```sh
   git tag v2.0.0
   git push origin v2.0.0
   ```

3. `.github/workflows/release.yml` builds these and attaches them to a **draft** GitHub
   Release:

   | Platform | Files |
   | --- | --- |
   | Windows | MSI and NSIS installers |
   | Linux | AppImage, `.deb` and `.rpm` |
   | Linux | The `podstudio` CLI |

4. Check the draft, write the notes and publish it.

The MSI installs silently with `msiexec /i PodStudio.msi /quiet`, which is what the
Microsoft Store needs for Win32 apps.

## Windows

### Code signing (needed before selling)

Unsigned installers get SmartScreen warnings, which cost sales.

- **Azure Artifact Signing** (formerly Trusted Signing) is the cheapest route: about
  $10 a month, with no hardware token. Signing an individual developer's app needs
  identity validation.
- Tauri can sign through it: set `bundle.windows.signCommand` to the Artifact Signing CLI
  and add its credentials as repository secrets.

### The PodStudio driver

Full control on Windows uses the KMDF driver in `drivers/windows-kmdf`. Windows only
loads kernel drivers signed by Microsoft:

1. Get an **EV code signing certificate**. Partner Center hardware requires one.
2. Register in the **Partner Center hardware program**.
3. Submit the driver for **attestation signing**. It's quicker than full WHQL and enough
   for Windows 10 and 11 client machines.
4. Ship the signed `.sys`/`.inf`/`.cat` with the installer, or as a separate
   "PodStudio Driver" installer.

Until the driver is signed, Windows users get the Free features. Sell Pro on Windows
after this is done.

### Microsoft Store

The Store accepts Win32 apps as an MSI or EXE that installs silently. Non-game apps
can use their own payments **with no Store fee**, so keep Stripe.

1. Reserve the name in Partner Center and choose the MSI/EXE app type.
2. Point it at the versioned MSI URL from the GitHub Release.
3. Listing: screenshots from `docs/v2`, Free vs Pro text from `docs/selling.md`, and a
   privacy policy. PodStudio collects nothing; the policy can say so.

Kernel drivers are not confirmed to be allowed inside a Store install. List the app in
the Store and offer the signed driver as a separate download from the Pro page.

## Linux

| Channel | Notes |
| --- | --- |
| **GitHub Releases** | The AppImage, `.deb` and `.rpm` from the release workflow. |
| **AUR** | A `podstudio-bin` PKGBUILD that installs the `.deb` contents. Update `pkgver` and `sha256sums` each release. This is the easiest reach for Arch and Hyprland users. |
| **Flathub** | Needs a manifest with `--allow=bluetooth`, `--system-talk-name=org.bluez`, `--socket=pulseaudio` and `--talk-name=org.freedesktop.Notifications`, plus a review. Raw L2CAP sockets may need `--share=network`. Test the sandbox before submitting. |

The `.deb` and `.rpm` register the `podstudio://` link handler through their desktop
file. The AppImage registers it the first time it runs.
