# PodStudio in your desktop's panel

The battery and the noise control in the bar you already have, with a picture of the
headphones you connect and your desktop's own look.
They come with PodStudio 3.1 and later; each one only has to be turned on once. PodStudio has
to be running, and while a panel shows your headphones its tray icon steps aside.

They follow your system's language: English, Spanish or Catalan.

| | Battery | Noise control and switches | Needs |
| --- | :---: | :---: | --- |
| GNOME | ✓ | ✓ | GNOME 46 or later |
| KDE | ✓ | ✓ | Plasma 6 |
| Cinnamon | ✓ | ✓ | |
| Omarchy | ✓ | ✓ | The `podstudio` command |
| DankMaterialShell | ✓ | ✓ | The `podstudio` command |
| Waybar | ✓ | With clicks | The `podstudio` command |
| Xfce | ✓ | In PodStudio's window | Generic Monitor and the `podstudio` command |

## GNOME

Log out and in after installing PodStudio, and turn it on in the Extensions app or with:

```sh
gnome-extensions enable podstudio@aleixbertranandreu.github.io
```

It adds an icon to the top bar and a button to Quick Settings.

## KDE Plasma

Right-click the panel, choose *Add or Manage Widgets* and drag PodStudio to where you want it.
The middle button goes to the next noise control mode.

## Cinnamon

Right-click the panel, choose *Applets* and add PodStudio.

## Omarchy

```sh
mkdir -p ~/.config/omarchy/plugins
ln -s /usr/share/podstudio/omarchy/* ~/.config/omarchy/plugins/
omarchy restart shell
omarchy plugin enable aleixbertranandreu.podstudio
```

Click for the controls, middle button for the next mode, right button to connect or disconnect.

## DankMaterialShell

```sh
mkdir -p ~/.config/dms/plugins    # ~/.config/DankMaterialShell/plugins before version 2
ln -s /usr/share/podstudio/dms/* ~/.config/dms/plugins/
```

Then *Settings → Plugins*: scan, turn PodStudio on, and add it to the bar or the control centre.

## Waybar

```jsonc
"custom/podstudio": {
  "exec": "podstudio watch --waybar",
  "return-type": "json",
  "format": "󰋋 {}",
  "on-click": "podstudio toggle",
  "on-click-middle": "podstudio cycle",
  "on-click-right": "podstudio quick-connect"
}
```

It changes the moment the headphones do, with nothing running every few seconds. For the
style there's a class for the state (`ready`, `connecting`, `away`, `none`, `stopped`), one for
the mode (`anc`, `transparency`, `adaptive`, `off`) and `low`:

```css
#custom-podstudio.low { color: #e66100; }
#custom-podstudio.away, #custom-podstudio.none, #custom-podstudio.stopped { opacity: 0.5; }
```

The icon needs a [Nerd Font](https://www.nerdfonts.com).

## Xfce

Add a *Generic Monitor* to the panel, untick its label and give it this command, every 5
seconds or so:

```sh
podstudio status --genmon
```

A click opens PodStudio.

## Without a package

The AppImage installer leaves all of this in `~/.local/share` instead of `/usr/share`.

## For your own bar

`podstudio watch` prints a line of JSON right away and another for every change, also when
PodStudio starts or stops:

```json
{
  "version": 1,
  "status": "ready",
  "name": "My AirPods",
  "model": "AirPods Pro 3",
  "shape": "buds",
  "detail": "Adaptive",
  "level": 79,
  "low": false,
  "batteries": [
    { "id": "left", "label": "Left", "level": 82, "charging": false, "low": false, "old": false,
      "picture": "/usr/share/podstudio/devices/airpods_pro-left.png" }
  ],
  "modes": [{ "id": "adaptive", "label": "Adaptive", "active": true }],
  "strength": { "label": "Adaptive level", "less": "Less noise", "more": "More noise", "value": 40 },
  "switches": [{ "id": "conversation", "label": "Conversation awareness", "on": true }],
  "labels": {
    "open": "Open PodStudio", "connect": "Connect", "connecting": "Connecting…",
    "disconnect": "Disconnect", "noise": "Noise control"
  }
}
```

- `status`: `ready`, `connecting`, `away` (not connected), `none` (nothing paired) or `stopped`
  (PodStudio isn't running; then only `name`, `detail`, the empty lists and `labels.open` come).
- `shape`: `buds` or `headphones`.
- `level`: the lowest earbud, or `null`. `old` marks a level that is the last one known.
- `picture`: a square PNG of that part of these headphones, to put over its battery, or `null`.
- `modes`, `switches` and `strength` only have what these headphones can do now: draw what
  comes. `strength` is `null` outside Adaptive.
- `label`s and `detail` are ready to show, in the user's language.

`version` goes up if something here changes its meaning. New fields may come without that.

To ask for things: `podstudio anc`, `transparency`, `adaptive`, `off`, `cycle`, `connect`,
`disconnect`, `toggle`, `strength 0-100` and
`switch conversation|personalized_volume|spatial on|off`.
They fail with a message if it didn't work.

With Quickshell, [`panels/quickshell`](../panels/quickshell) has the state, the icons and the
whole card, ready to go in a popup of yours.

The same is on the session bus, at `io.github.aleixbertranandreu.PodStudio`: the `State`
property, with its change signal, and the methods `Act`, `Switch`, `SetStrength` and
`ToggleWindow`. A panel that shows the headphones calls `ShowPanel`, so that the tray icon
hides, and `HidePanel` when it goes. If it closes without saying so, the icon comes back.

The pictures come from the app's own renders, with `python3 art/panels.py`.

Your heart rate is never in any of this.

## Working on them

```sh
panels/build.sh                              # puts them together in panels/dist/share
dbus-run-session -- panels/dev/fake.py low   # stands in for PodStudio: ready, low, max, beats,
                                             # away, none. `low long` shows the longest words
```
