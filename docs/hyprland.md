# PodStudio on Hyprland

Wayland doesn't let apps place their own windows, so PodStudio can't anchor
its popover to the tray icon the way it does on Windows and X11. Two window
rules make it behave like a native popover.

## Window rules

Add to `~/.config/hypr/hyprland.conf` (Hyprland 0.48+ syntax):

```ini
# Popover: floating, pinned, top-right under the bar, no frame
windowrule = float, title:^(PodStudio)$
windowrule = pin, title:^(PodStudio)$
windowrule = move 100%-w-12 52, title:^(PodStudio)$
windowrule = noborder, title:^(PodStudio)$
windowrule = noshadow, title:^(PodStudio)$
windowrule = rounding 12, title:^(PodStudio)$

# Case pop-up: it draws and animates itself at the bottom of the screen
windowrule = float, title:^(PodStudio Proximity)$
windowrule = pin, title:^(PodStudio Proximity)$
windowrule = noanim, title:^(PodStudio Proximity)$
windowrule = noborder, title:^(PodStudio Proximity)$
windowrule = noshadow, title:^(PodStudio Proximity)$
windowrule = noblur, title:^(PodStudio Proximity)$
windowrule = noinitialfocus, title:^(PodStudio Proximity)$
windowrule = opacity 1 override 1 override, title:^(PodStudio Proximity)$
```

Change `52` to the height of your bar plus a small gap. For a bar at the
bottom, use `move 100%-w-12 100%-h-52`.

The popover hides itself when it loses focus, like a menu. It also sizes
itself to each page through Hyprland's IPC, keeping the edge nearest the bar
in place, so don't add a `size` rule.

## Waybar

Show battery in the bar and open PodStudio on click:

```jsonc
"custom/podstudio": {
  "exec": "podstudio status",
  "return-type": "json",
  "interval": 5,
  "on-click": "podstudio toggle"
}
```

## Start in the tray

Launch with `--hidden` from your autostart so PodStudio starts in the tray:

```ini
exec-once = podstudio-desktop --hidden
```
