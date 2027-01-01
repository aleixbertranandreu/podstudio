<div align="center">

<picture>
  <source media="(prefers-reduced-motion: reduce) and (prefers-color-scheme: dark)" srcset="docs/readme/hero-dark.png">
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/readme/hero-light.png">
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/hero-dark.webp">
  <img src="docs/readme/hero-light.webp" width="100%" alt="The PodStudio name. A charging case opens, the earbuds fly out, turn around and go back in.">
</picture>

# Your AirPods don't need a Mac.

They jump between your Linux computer and your iPhone, play Spatial Audio that<br>
follows your head, and show your heart rate live.

**PodStudio** is a tiny Rust app that lives in your tray. Free, open source, no account, no telemetry.

```sh
curl -fsSL https://aleixbertranandreu.github.io/podstudio/install.sh | sh
```

[**Try it in your browser**](https://aleixbertranandreu.github.io/podstudio/) &nbsp;·&nbsp; [**Install**](#install) &nbsp;·&nbsp; [What works](#what-works) &nbsp;·&nbsp; [Help out](CONTRIBUTING.md)

[![CI](https://github.com/aleixbertranandreu/podstudio/actions/workflows/ci.yml/badge.svg)](https://github.com/aleixbertranandreu/podstudio/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/aleixbertranandreu/podstudio)](https://github.com/aleixbertranandreu/podstudio/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/handover-dark.svg"><img src="docs/readme/handover-light.svg" width="100%" alt="Press play on the computer or the iPhone, and the headphones move to it in about half a second"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/spatial-dark.svg"><img src="docs/readme/spatial-light.svg" width="100%" alt="Seen from above, a head with earbuds turns while two speakers stay in place"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/heart-dark.svg"><img src="docs/readme/heart-light.svg" width="49%" alt="The heart rate card, measuring live"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/tuned-dark.svg"><img src="docs/readme/tuned-light.svg" width="49%" alt="Transparency tuned separately for the left and the right ear"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/mic-dark.svg"><img src="docs/readme/mic-light.svg" width="100%" alt="When the microphone turns on, usual Bluetooth drops to call quality. With PodStudio the music stays in stereo."></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/modes-dark.svg"><img src="docs/readme/modes-light.svg" width="100%" alt="The app switching between Off, Cancellation, Transparency and Adaptive, and what each one does to the sound around you"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/popup-dark.svg"><img src="docs/readme/popup-light.svg" width="49%" alt="A battery pop-up slides in when you open the case"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/ear-dark.svg"><img src="docs/readme/ear-light.svg" width="49%" alt="Music pauses when you take an earbud out and resumes when you put it back"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/equalizer-dark.svg"><img src="docs/readme/equalizer-light.svg" width="49%" alt="A five-band equalizer moving between presets"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/terminal-dark.svg"><img src="docs/readme/terminal-light.svg" width="49%" alt="podstudio anc, podstudio transparency, podstudio toggle"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/light-dark.svg"><img src="docs/readme/light-light.svg" width="100%" alt="The window opens 0.45 seconds after clicking the tray icon. A 6 MB download, 7 MB of memory in the tray."></picture>

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/family-dark.svg"><img src="docs/readme/family-light.svg" width="100%" alt="AirPods, AirPods Pro, AirPods Max and Beats models"></picture>

<sub>30 models. The app only shows what yours can do.</sub>

</div>

## Like on a Mac, without the Mac

What a Mac does with your AirPods, and what PodStudio does on Linux:

| On a Mac | On Linux, with PodStudio |
| --- | --- |
| Battery of each bud and the case | ✓ Exact, and in your desktop and your bar |
| Moves to and from your iPhone when you press play | ✓ |
| Noise Cancellation, Transparency and Adaptive | ✓ |
| Conversation Awareness and Personalized Volume | ✓ |
| Pauses when you take one out | ✓ |
| Choose what press and hold switches between, and their name | ✓ |
| Transparency tuned for each ear | ✓ |
| An equalizer | ✓ Five bands |
| Records without losing the stereo | ✓ |
| Spatial Audio that follows your head | ✓ In stereo, with any app. No Dolby Atmos |
| Answers calls with a nod | Not yet |
| Pauses when you fall asleep | Not yet |
| Siri, Find My and firmware updates | No |

And your **live heart rate**, a **pop-up** when you open the case and a **command** for your
bar and your scripts. Some of it needs a model that has it: the app only shows what yours can do.

<a name="what-works"></a>

<details><summary><b>How the headphones move to your iPhone and back</b></summary>

Turn it on in Settings. Both stay connected, and the headphones
go to whichever starts playing; a call is never interrupted. Headphones only do this between
Apple devices, so your computer introduces itself as one to everything it connects to over
Bluetooth. PodStudio asks for your password to change that, and can undo it. You pair your
headphones with the computer once more, and the iPhone keeps them.

</details>

<details><summary><b>How Spatial Audio works</b></summary>

Turn it on in Settings, in your desktop's panel or with `podstudio switch spatial on`. Any
sound that goes to your headphones then comes from two speakers in front of you, worked out
with how a real head hears them. With AirPods Pro, AirPods Max and AirPods 3 or later, they
also stay there when you turn your head; on any other headphones they stay in front of you.

It's made from stereo, so there's no Dolby Atmos and nothing behind you. Bluetooth takes a
fifth of a second to reach your ears, so PodStudio works out where your head is going; a very
quick turn can still arrive a moment late. It adds 0.1 ms of its own and takes about 1% of
one processor core. Following your head has only been tried on AirPods Pro 3 so far.

</details>

<details><summary><b>How it measures your heart rate, and who sees it</b></summary>

It measures only after you press Measure, and takes about six seconds to
start. Readings stay in the app's memory: they're never saved, and other programs can't ask
for them. It isn't a medical device.

</details>

<details><summary><b>What it sends over the internet</b></summary>

One question a day to GitHub, when you open the window: which version is the latest. If yours is
older, a line in the window says so. You can turn it off in Settings, under More settings.

"Tell us how it goes", in the same place, opens a form on GitHub with your model and a technical
report already written, without your name, addresses or serial numbers. You read it there, and
nothing is sent until you press the button.

</details>

<details><summary><b>How the microphone stays in stereo</b></summary>

Over Bluetooth, using a headset's microphone normally drops
your music to call quality. AirPods Pro 2 and 3 and AirPods 4 can also send it another way,
and PodStudio offers it to every app as one more microphone. It turns on when something
records, and off two seconds after. It takes about half a second to start, so wait a moment
before you speak.

Your music pauses while you record and starts again afterwards, because browsers remove the
echo of what they play and can take part of your voice with it. You can turn that off in
Settings and keep listening while you talk. The headphones may then sound a bit worse, though
far from call mode, and you'll hear a very short gap when the microphone turns off.

It needs `libfdk-aac`, which Fedora and Arch install with PipeWire; on Ubuntu it's
`libfdk-aac2`, and on Debian that package is in `non-free`. Without it you get the usual call
mode. So far it's only been tried on AirPods Pro 3.

</details>

<details><summary><b>How light it is, measured</b></summary>

Measured on a Fedora laptop, waiting for the headphones: 7 MB of memory in the tray and 0.2% of one
processor core. The equalizer and Spatial Audio share one filter, which adds about 4 MB while it's on.

The window is another program, with a web engine inside. It takes about 90 MB while it's open, and
half a minute after you close it, it's gone. Opening it takes 0.45 seconds, or a full second
the first time.

</details>

<details><summary><b>Linux and Windows, side by side</b></summary>

| | Linux | Windows (beta) |
| --- | :---: | :---: |
| Battery for each bud and the case | ✓, exact | ✓, in steps of 10% |
| Pause when you take them off | ✓ | ✓ |
| Pop-up when the case opens | ✓ | ✓ |
| Connect when you put them on | ✓ | – |
| Panels for your desktop | ✓ | – |
| Volume | ✓ | ✓ |
| Noise control | ✓ | – |
| Settings stored in the headphones | ✓ | – |
| Equalizer | ✓ (WirePlumber 0.5+) | – |
| Spatial Audio, on any headphones | ✓ (WirePlumber 0.5+) | – |
| Spatial Audio that follows your head | ✓ | – |
| Microphone in stereo (AirPods with the H2 chip) | ✓ (needs libfdk-aac) | – |
| Codec, microphone choice and test | ✓ | – |
| Move to and from your iPhone | ✓ | – |
| Heart rate (AirPods Pro 3; not tried on Powerbeats Pro 2) | ✓ | – |
| Transparency for each ear | ✓ | – |
| Head tracking, with OpenTrack output | ✓ | – |
| Connect and disconnect from the app | ✓ | – |

Windows only lets kernel drivers open the channel that noise control needs, and only loads
drivers signed by Microsoft. The releases don't ask you to turn off Secure Boot to get
around that. There's a [test package](packaging/windows/README.md) with an experimental driver,
not tried with headphones yet.

</details>

The interface follows your system's language: English, Spanish or Catalan.

## Install

Pair your headphones in your Bluetooth settings first. You need BlueZ and PipeWire, on a
64-bit PC or ARM.

```sh
curl -fsSL https://aleixbertranandreu.github.io/podstudio/install.sh | sh
```

[The script](site/install.sh) finds your distribution, installs the right package and the
`podstudio` command, and updates them when you run it again. We've tried it on clean Ubuntu
24.04, Debian 12, Fedora 43, Arch and openSUSE Tumbleweed.

<details><summary>Install the package yourself</summary>

**Fedora**

```sh
sudo dnf install https://github.com/aleixbertranandreu/podstudio/releases/download/v3.3.0/PodStudio-3.3.0-1.x86_64.rpm
```

**Debian and Ubuntu**

```sh
curl -LO https://github.com/aleixbertranandreu/podstudio/releases/download/v3.3.0/PodStudio_3.3.0_amd64.deb
sudo apt install ./PodStudio_3.3.0_amd64.deb
```

**Arch**

```sh
git clone https://github.com/aleixbertranandreu/podstudio
cd podstudio/packaging/aur
makepkg -si
```

<a name="nixos"></a>**NixOS and Nix**

```sh
nix run github:aleixbertranandreu/podstudio
```

To install it, add the flake to your inputs and `podstudio.packages.${system}.default` to
`environment.systemPackages`.

**ARM64:** the installer picks the right package. By hand, change `amd64` for `arm64` or
`x86_64` for `aarch64` in the commands above.

**Any other distribution:** the `.AppImage` in [Releases](https://github.com/aleixbertranandreu/podstudio/releases/latest).

</details>

**Windows 10 and 11 (beta):** the `.msi` or `-setup.exe` in
[Releases](https://github.com/aleixbertranandreu/podstudio/releases/latest). They aren't signed, so
SmartScreen warns you.

### In your desktop's panel

<img src="docs/readme/panels.png" width="100%" alt="PodStudio's panel in GNOME, KDE Plasma, Cinnamon and Omarchy, each with the look of its desktop">

Battery, noise control and switches where your desktop has everything else, with its own look:
**GNOME, KDE Plasma, Cinnamon, Omarchy** and **DankMaterialShell**, and the battery in **Waybar**
and **Xfce**. They come with PodStudio; [docs/panels.md](docs/panels.md) says how to turn yours on,
and how to make your own.

PodStudio also gives the battery to the system (BlueZ and UPower), so desktops that show the
one of Bluetooth devices show yours. With two earbuds, it's the lower one.

### Hyprland and scripts

The `podstudio` command controls the running app, and comes with every package. If you downloaded
the `.AppImage` yourself, add it with:

```sh
curl -L https://github.com/aleixbertranandreu/podstudio/releases/download/v3.3.0/podstudio-cli-linux-x86_64.tar.gz | sudo tar xz -C /usr/local/bin podstudio
```

```sh
podstudio watch           # what your headphones do, as JSON, live
podstudio toggle          # open or close the window
podstudio popup           # show the battery pop-up
podstudio cycle           # next noise control mode
podstudio transparency    # or anc, adaptive, off
```

[docs/hyprland.md](docs/hyprland.md) has the window rules and autostart.
If the pop-up only shows after connecting, see [docs/bluetooth.md](docs/bluetooth.md).

## Does it work with mine?

PodStudio knows 30 models, and the app only shows what yours supports. It's developed on
**AirPods Pro 3**, so if yours does something odd, tell us and we'll fix it.

| | |
| --- | --- |
| **AirPods** | 1, 2, 3, 4, 4 with noise cancellation and 5 |
| **AirPods Pro** | 1, 2 (Lightning and USB-C) and 3 |
| **AirPods Max** | Lightning, USB-C and 2 |
| **Beats, in-ear** | Fit Pro, Studio Buds, Studio Buds+, Solo Buds, Powerbeats Pro 1 and 2, Powerbeats Fit, Powerbeats, Powerbeats³, Flex, BeatsX |
| **Beats, over-ear** | Studio Pro, Studio³, Solo 4, Solo³, Solo Pro |

**Have one of these? [Tell us how it goes](https://github.com/aleixbertranandreu/podstudio/discussions/5)**, even if everything works.
It's the most useful thing you can do for the project. If you like
PodStudio, a star helps other people with AirPods and Linux find it. The details of each model and message
are in [docs/protocol.md](docs/protocol.md).

## Alternatives

- **[LibrePods](https://github.com/librepods-org/librepods)** covers Android and Linux,
  has a large community and goes further with the protocol, including hearing aid features.
- **[MousePods](https://github.com/starman-tech/Mousepods)** turns the movement of your head into
  a mouse, a game controller or spatial audio, with surround too.
- **[MagicPods](https://magicpods.app/)** is a paid, mature app for Windows.

PodStudio's focus is a small, native-feeling app for the Linux desktop, with a CLI for bars
and shortcuts and an equalizer that only touches your headphones.

## Building

```sh
cargo test --workspace

# Desktop app. Linux needs the webkit2gtk-4.1 development package.
cd apps/desktop
npm install
npm run tauri dev
```

| Path | |
| --- | --- |
| `crates/podstudio-core` | Models, AAP and BLE codecs, shared state |
| `crates/podstudio-linux` | BlueZ, L2CAP, PipeWire and MPRIS |
| `crates/podstudio-windows` | WinRT Bluetooth, Core Audio and media controls |
| `crates/podstudio-dsp` | Spatial Audio and the equalizer |
| `crates/podstudio-cli` | `podstudio`: the app in the tray, and its commands |
| `apps/desktop` | Its window (Tauri and React) |
| `panels` | The panels for each desktop |
| `art` | 3D models and scripts behind the pictures |
| `site` | The website |
| `drivers/windows-kmdf` | Experimental Windows driver |
| `drivers/windows-apo` | Spatial Audio and the equalizer inside Windows, experimental |
| `packaging/windows` | The test package for Windows |

[CONTRIBUTING.md](CONTRIBUTING.md) has the interface demo, the checks and what's most
needed.

## Credits

The protocol work builds on the reverse engineering and documentation of
[LibrePods](https://github.com/librepods-org/librepods). The details of the stereo microphone come
from [WPods](https://github.com/FPNDev/wpods) and [linpods](https://github.com/DriftDeV/linpods).
The heart rate builds on [autopods](https://github.com/voltcrash/autopods),
[Linux Client for AirPods Pro](https://github.com/ozankenangungor/linux-client-for-airpods-pro) and
LibrePods, and sharing with an iPhone on LibrePods and
[airpods-linux](https://github.com/RSLLES/airpods-linux).

How each direction sounds in Spatial Audio comes from
[measurements of a KEMAR dummy head](crates/podstudio-linux/sound/README.md) by Bill Gardner and
Keith Martin, MIT Media Lab, 1994.

The pictures are renders of [our own 3D models](art/README.md), not product photos.

[MIT](LICENSE) licensed. PodStudio isn't affiliated with, or endorsed by, Apple or Beats.
AirPods and Beats are trademarks of Apple Inc., used here only to say what the app works with.
