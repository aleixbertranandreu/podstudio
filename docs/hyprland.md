# PodStudio on Hyprland

PodStudio works on Hyprland without any setup: the window floats, and the case pop-up
places and animates itself at the bottom of the screen.

Wayland doesn't let apps choose where their windows go, so the window opens in the centre.
These rules put it under the bar, like a menu, without Hyprland's border and shadow.

## Window rules

**Hyprland 0.55 and later**, in `~/.config/hypr/hyprland.lua`:

```lua
hl.window_rule({
  match = { title = "^(PodStudio)$" },
  float = true,
  pin = true,
  move = { "monitor_w - window_w - 12", "52" },
  border_size = 0,
  no_shadow = true,
  rounding = 12,
})
```

**Hyprland 0.53 and 0.54**, in `~/.config/hypr/hyprland.conf`:

```ini
windowrule = match:title ^(PodStudio)$, float on, pin on, move (monitor_w-window_w-12) 52, border_size 0, no_shadow on, rounding 12
```

<details>
<summary>Hyprland 0.48 to 0.52</summary>

```ini
windowrule = float, title:^(PodStudio)$
windowrule = pin, title:^(PodStudio)$
windowrule = move 100%-w-12 52, title:^(PodStudio)$
windowrule = noborder, title:^(PodStudio)$
windowrule = noshadow, title:^(PodStudio)$
windowrule = rounding 12, title:^(PodStudio)$
```

</details>

Change `52` to the height of your bar plus a small gap.

The window hides itself when it loses focus, like a menu. It also sizes itself to each page
through Hyprland's IPC, keeping the edge nearest the bar in place, so don't add a `size` rule.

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

```lua
-- Hyprland 0.55 and later
hl.on("hyprland.start", function()
  hl.exec_cmd("podstudio-desktop --hidden")
end)
```

```ini
# Earlier versions
exec-once = podstudio-desktop --hidden
```
