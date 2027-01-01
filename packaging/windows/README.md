# PodStudio for Windows 10 and 11 (x64)

**This is a test version.** Start with the app alone, which changes nothing inside Windows, and go
on to the driver another day.

If you have the first test version, the one in a ZIP, remove it before: Windows Settings, *Apps*,
*PodStudio*. It takes its optional parts out too.

## 1. The app

Open `PodStudio_…_x64-setup.exe`. Windows will say it doesn't know who made it, because it isn't
signed by a company: *More info*, *Run anyway*. It installs in `Program Files`, and its icon appears
next to the clock.

This already does: battery of each earbud and the case, the pop-up when the case opens, connecting
and disconnecting, volume, microphone and its test, pausing when you take them off, low battery
alerts and shortcuts that work in any app. For scripts, there's
`"C:\Program Files\PodStudio\podstudio.exe"`.

To remove it, with everything it added: Windows Settings, *Apps*, *PodStudio*.

## 2. Noise control and settings: the driver

It adds noise control, connecting when you put them on, conversation awareness, renaming, press and
hold, heart rate and head tracking. The installer offers it at the end, unticked. Later, it's in
*Settings*, *More settings*, *Optional parts and shortcuts*, and the same button removes it.

Microsoft hasn't signed it, so it needs Secure Boot off and Windows in test mode. Before:

- **It runs inside Windows.** If it fails, the computer can stop with a blue screen. PodStudio makes
  a restore point first if Windows lets it, but save your work.
- **Have your BitLocker recovery key at hand** if the disk is encrypted: turning Secure Boot off can
  make Windows ask for it. It's in <https://aka.ms/myrecoverykey>.
- Test mode accepts other drivers signed this way too, and some games with anti-cheat won't start.

PodStudio says how far it got:

| It says | What to do |
|---|---|
| First turn Secure Boot off | It's in the computer's firmware settings (BIOS) |
| Its files aren't there | Look at the antivirus' history, and install PodStudio again |
| Restart the computer | Just that |
| Copied. Connect your headphones | If it stays like this, remove them from Windows' Bluetooth and pair them again |
| Windows doesn't start it (code …) | Send us that number |
| Working | Nothing |

If Windows doesn't start after installing it, go to *Troubleshoot*, *Advanced options*, and use
*System Restore*, or *Startup Settings* for safe mode. From there, in a terminal opened as
administrator: `"C:\Program Files\PodStudio\podstudio.exe" setup driver remove --yes`.

## Spatial Audio and the equalizer

They aren't in this version. The component they need comes back when it can check by itself that
Windows still has sound, and take itself out otherwise.

## What's still only on Linux

- Sharing the headphones with an iPhone, custom transparency and loud sound reduction. They need the
  computer to introduce itself as an Apple device; see below.
- Spatial Audio and the equalizer, for now.
- Choosing the codec, and their microphone with stereo sound. Windows decides those.
- Bringing the headphones back when something starts playing, and the desktop panels.

## For development: does Windows let us introduce ourselves as Apple?

`podstudio-sdp-poc.exe` finds out. Quit PodStudio first.

```powershell
# Leave it open, and pair your headphones again from Windows' Bluetooth settings.
& "C:\Program Files\PodStudio\podstudio-sdp-poc.exe"

# In another terminal, with the driver installed. The address is in Settings, More settings,
# Advanced, Diagnostics.
& "C:\Program Files\PodStudio\podstudio-sdp-poc.exe" --probe-att AA:BB:CC:DD:EE:FF
```

If the second one shows the transparency settings, what's missing above can be done on Windows too.
