# PodStudio for Windows 10 and 11 (x64)

**This is a test version.** It compiles and passes its tests, but it has never run with real
headphones on a real computer. Start with the first part, which changes nothing inside Windows.

## 1. The app

Extract the whole ZIP and open `Install PodStudio.cmd`. Windows will say it doesn't know who made
it, because it isn't signed by a company: *More info*, *Run anyway*. It installs for your user
only, and its icon appears next to the clock.

This already does: battery of each earbud and the case, the pop-up when the case opens, connecting
and disconnecting, connecting when you put them on, volume, microphone and its test, pausing when
you take them off, low battery alerts, shortcuts that work in any app, and the `podstudio` command.

To remove it: Windows Settings, *Apps*, *PodStudio*.

## 2. Optional parts

In PodStudio: *Settings*, *More settings*, *Optional parts and shortcuts*. Each one opens a window
that explains what it changes and asks before doing anything. The same button removes it.

| Part | What it adds | What it asks of Windows |
|---|---|---|
| Noise control and settings | Noise control, conversation awareness, renaming, press and hold, heart rate, head tracking | A driver that Microsoft hasn't signed: Secure Boot off and Windows in test mode |
| Spatial Audio and equalizer | Both, only on your headphones | Accepting sound components that Microsoft hasn't signed |

Before the driver:

- **It runs inside Windows.** If it fails, the computer can stop with a blue screen. PodStudio makes
  a restore point first, but save your work.
- **Have your BitLocker recovery key at hand** if the disk is encrypted: turning Secure Boot off can
  make Windows ask for it. It's in <https://aka.ms/myrecoverykey>.
- Test mode accepts other drivers signed this way too, and some games with anti-cheat won't start.

If Windows doesn't start after installing it, go to *Troubleshoot*, *Advanced options*, and use
*System Restore*, or *Startup Settings* for safe mode. From there, `podstudio setup driver remove`
in a terminal opened as administrator takes it out.

With the sound component, apps with protected music or films may refuse to play while it's there.

## What's still only on Linux

- Sharing the headphones with an iPhone, custom transparency and loud sound reduction. They need the
  computer to introduce itself as an Apple device; see below.
- Choosing the codec, and their microphone with stereo sound. Windows decides those.
- Bringing the headphones back when something starts playing, and the desktop panels.

## For development: does Windows let us introduce ourselves as Apple?

`podstudio-sdp-poc.exe` finds out. Quit PodStudio first.

```powershell
# Leave it open, and pair your headphones again from Windows' Bluetooth settings.
.\podstudio-sdp-poc.exe

# In another terminal, with the driver installed. The address is in Settings, More settings,
# Advanced, Diagnostics.
.\podstudio-sdp-poc.exe --probe-att AA:BB:CC:DD:EE:FF
```

If the second one shows the transparency settings, what's missing above can be done on Windows too.
