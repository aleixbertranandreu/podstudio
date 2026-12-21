"""Theme-aware photorealistic AirPods hero strip & Apple Control Center Cairo widgets."""

from __future__ import annotations

import math
from pathlib import Path
from typing import Optional

import cairo
import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Rsvg", "2.0")
from gi.repository import GLib, Gtk, Rsvg

from aap import MODE_ADAPTIVE, MODE_ANC, MODE_OFF, MODE_TRANSPARENCY

ASSETS_DIR = Path(__file__).resolve().parent / "assets"

MODE_ACCENTS_DARK = {
    MODE_ANC: (0.04, 0.52, 1.0),           # Apple System Blue
    MODE_TRANSPARENCY: (0.19, 0.82, 0.35), # Apple System Green
    MODE_ADAPTIVE: (0.37, 0.36, 0.90),     # Apple System Indigo
    MODE_OFF: (0.55, 0.57, 0.62),
    None: (0.45, 0.48, 0.54),
}

MODE_ACCENTS_LIGHT = {
    MODE_ANC: (0.0, 0.48, 1.0),
    MODE_TRANSPARENCY: (0.15, 0.72, 0.30),
    MODE_ADAPTIVE: (0.34, 0.34, 0.84),
    MODE_OFF: (0.48, 0.50, 0.55),
    None: (0.48, 0.50, 0.55),
}


def _rounded_rect(cr: cairo.Context, x: float, y: float, w: float, h: float, r: float) -> None:
    r = min(r, w / 2, h / 2)
    cr.new_sub_path()
    cr.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    cr.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    cr.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    cr.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
    cr.close_path()


def _load_png(name: str) -> Optional[cairo.ImageSurface]:
    path = ASSETS_DIR / name
    if not path.exists():
        return None
    try:
        return cairo.ImageSurface.create_from_png(str(path))
    except Exception:
        return None


def _load_svg_mask(name: str, size: int = 160) -> Optional[cairo.ImageSurface]:
    path = ASSETS_DIR / name
    if not path.exists():
        return None
    try:
        handle = Rsvg.Handle.new_from_file(str(path))
        surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, size, size)
        cr = cairo.Context(surf)
        vp = Rsvg.Rectangle()
        vp.x = 0
        vp.y = 0
        vp.width = float(size)
        vp.height = float(size)
        handle.render_document(cr, vp)
        return surf
    except Exception:
        return None


class AirPodsHeroStrip(Gtk.DrawingArea):
    """Studio-rendered AirPods Pro L / Case / R strip with smooth theme-aware lighting & motion.

    Timer runs ONLY while mapped & connected (~30fps eased motion, 0% CPU when closed).
    """

    def __init__(self) -> None:
        super().__init__()
        self.set_content_width(296)
        self.set_content_height(84)
        self.set_hexpand(True)

        self._img_left = _load_png("airpods_pro_left.png")
        self._img_right = _load_png("airpods_pro_right.png")
        self._img_case = _load_png("airpods_pro_case.png")
        self._svg_buds = _load_svg_mask("pods-buds-symbolic.svg", 160)
        self._svg_max = _load_svg_mask("pods-max-symbolic.svg", 160)

        self._connected = False
        self._light = False
        self._kind = "pro"
        self._mode: Optional[int] = None
        self._left_chg = False
        self._right_chg = False
        self._case_chg = False
        self._case_live = False
        self._phase = 0.0
        self._rgb = [0.45, 0.48, 0.54]
        self._timer_id: Optional[int] = None

        self.set_draw_func(self._draw)
        self.connect("map", lambda _: self._sync_timer())
        self.connect("unmap", lambda _: self._stop_timer())

    def set_light(self, light: bool) -> None:
        self._light = light
        self.queue_draw()

    def update_state(
        self,
        connected: bool,
        kind: str = "pro",
        mode: Optional[int] = None,
        left_chg: bool = False,
        right_chg: bool = False,
        case_chg: bool = False,
        case_live: bool = False,
        in_ear_count: int = 0,
    ) -> None:
        self._connected = connected
        self._kind = kind
        self._mode = mode
        self._left_chg = left_chg
        self._right_chg = right_chg
        self._case_chg = case_chg
        self._case_live = case_live
        self._sync_timer()
        self.queue_draw()

    def _sync_timer(self) -> None:
        if self._connected and self.get_mapped():
            if self._timer_id is None:
                self._timer_id = GLib.timeout_add(33, self._tick)
        else:
            self._stop_timer()

    def _stop_timer(self) -> None:
        if self._timer_id is not None:
            GLib.source_remove(self._timer_id)
            self._timer_id = None

    def _tick(self) -> bool:
        if not self.get_mapped() or not self._connected:
            self._timer_id = None
            return False
        self._phase = (self._phase + 0.045) % (math.pi * 2)
        palette = MODE_ACCENTS_LIGHT if self._light else MODE_ACCENTS_DARK
        target = palette.get(self._mode, palette[None])
        for i in range(3):
            self._rgb[i] += (target[i] - self._rgb[i]) * 0.14
        self.queue_draw()
        return True

    def _draw_surface(
        self, cr: cairo.Context, surf: cairo.ImageSurface, cx: float, cy: float, target_h: float, alpha: float
    ) -> None:
        sw, sh = surf.get_width(), surf.get_height()
        scale = target_h / float(sh)
        dw = sw * scale

        # Subtle realistic studio shadow on Light theme so white porcelain pops cleanly
        if self._light:
            cr.save()
            cr.translate(cx, cy + target_h * 0.44)
            cr.scale(1.2, 0.28)
            sh_r = dw * 0.48
            sg = cairo.RadialGradient(0, 0, 1, 0, 0, sh_r)
            sg.add_color_stop_rgba(0.0, 0.0, 0.0, 0.0, 0.18 * alpha)
            sg.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 0.0)
            cr.set_source(sg)
            cr.arc(0, 0, sh_r, 0, math.pi * 2)
            cr.fill()
            cr.restore()

        cr.save()
        cr.translate(cx - dw / 2.0, cy - target_h / 2.0)
        cr.scale(scale, scale)
        cr.set_source_surface(surf, 0, 0)
        cr.get_source().set_filter(cairo.FILTER_BEST)
        cr.paint_with_alpha(alpha)
        cr.restore()

    def _draw_bolt(self, cr: cairo.Context, x: float, y: float, scale: float = 1.0) -> None:
        cr.save()
        cr.translate(x, y)
        cr.scale(scale, scale)
        cr.set_source_rgba(0.16, 0.78, 0.34, 1.0)
        cr.move_to(1.5, -5.0)
        cr.line_to(-3.0, 0.6)
        cr.line_to(-0.1, 0.6)
        cr.line_to(-1.5, 5.0)
        cr.line_to(3.0, -0.6)
        cr.line_to(0.1, -0.6)
        cr.close_path()
        cr.fill()
        cr.restore()

    def _draw_wave_hint(self, cr: cairo.Context, cx: float, cy: float, r: float, g: float, b: float) -> None:
        if not self._connected or self._mode not in (MODE_ANC, MODE_TRANSPARENCY, MODE_ADAPTIVE):
            return
        t = self._phase / (math.pi * 2)
        base_a = 0.24 if self._light else 0.22
        if self._mode == MODE_ANC:
            for k in (0.0, 0.5):
                p = (t + k) % 1.0
                rad = 33.0 - 9.0 * p
                alpha = base_a * math.sin(p * math.pi)
                cr.set_source_rgba(r, g, b, alpha)
                cr.set_line_width(1.15)
                cr.arc(cx, cy, rad, 0, math.pi * 2)
                cr.stroke()
        else:
            for k in (0.0, 0.5):
                p = (t + k) % 1.0
                rad = 22.0 + 13.0 * p
                alpha = base_a * (1.0 - p)
                cr.set_source_rgba(r, g, b, alpha)
                cr.set_line_width(1.15)
                cr.arc(cx, cy, rad, -0.55, 0.55)
                cr.stroke()
                cr.arc(cx, cy, rad, math.pi - 0.55, math.pi + 0.55)
                cr.stroke()

    def _draw(self, _area: Gtk.DrawingArea, cr: cairo.Context, w: int, h: int) -> None:
        cx, cy = w / 2.0, h / 2.0
        bob = math.sin(self._phase) * 1.4 if self._connected else 0.0
        r, g, b = self._rgb if self._connected else (0.45, 0.48, 0.54)

        glow_a = (0.10 if self._light else 0.13) if self._connected else 0.03
        cr.save()
        cr.translate(cx, cy + 2)
        cr.scale(2.6, 0.72)
        ag = cairo.RadialGradient(0, 0, 2, 0, 0, 50)
        ag.add_color_stop_rgba(0.0, r, g, b, glow_a)
        ag.add_color_stop_rgba(0.65, r, g, b, glow_a * 0.30)
        ag.add_color_stop_rgba(1.0, r, g, b, 0.0)
        cr.set_source(ag)
        cr.arc(0, 0, 50, 0, math.pi * 2)
        cr.fill()
        cr.restore()

        alpha_bud = 1.0 if self._connected else (0.55 if self._light else 0.42)
        alpha_case = (0.98 if self._case_live else (0.58 if self._light else 0.48)) if self._connected else (0.44 if self._light else 0.34)

        if self._kind == "pro" and self._img_left and self._img_right and self._img_case:
            lx = cx - 104.0
            rx = cx + 104.0
            self._draw_wave_hint(cr, lx, cy - 2.0 + bob, r, g, b)
            self._draw_wave_hint(cr, rx, cy - 2.0 - bob * 0.85, r, g, b)
            self._draw_surface(cr, self._img_case, cx, cy + 4.0, 54.0, alpha_case)
            self._draw_surface(cr, self._img_left, lx, cy - 1.0 + bob, 66.0, alpha_bud)
            self._draw_surface(cr, self._img_right, rx, cy - 1.0 - bob * 0.85, 66.0, alpha_bud)
            if self._left_chg:
                self._draw_bolt(cr, lx + 20, cy + 26, 0.85)
            if self._right_chg:
                self._draw_bolt(cr, rx - 20, cy + 26, 0.85)
            if self._case_chg:
                self._draw_bolt(cr, cx, cy + 34, 0.8)
            return

        mask = self._svg_max if self._kind == "max" else self._svg_buds
        if mask is not None:
            self._draw_wave_hint(cr, cx, cy + bob * 0.6, r, g, b)
            target_h = 68.0
            scale = target_h / float(mask.get_height())
            dw = mask.get_width() * scale
            cr.save()
            cr.translate(cx - dw / 2.0, cy - target_h / 2.0 + bob * 0.6)
            cr.scale(scale, scale)
            if self._light:
                cr.set_source_rgba(0.11, 0.11, 0.12, alpha_bud)
            else:
                cr.set_source_rgba(0.95, 0.96, 0.98, alpha_bud)
            cr.mask_surface(mask, 0, 0)
            cr.restore()


class BatteryCapsule(Gtk.DrawingArea):
    """Compact Apple-style horizontal battery pill with charging bolt."""

    def __init__(self, width: int = 24, height: int = 12) -> None:
        super().__init__()
        self.set_content_width(width)
        self.set_content_height(height)
        self._level: Optional[int] = None
        self._charging = False
        self._connected = False
        self._cached = False
        self._light = False
        self.set_draw_func(self._draw)

    def set_light(self, light: bool) -> None:
        self._light = light
        self.queue_draw()

    def set_value(
        self, level: Optional[int], charging: bool = False, connected: bool = True, cached: bool = False
    ) -> None:
        self._level = level
        self._charging = charging
        self._connected = connected
        self._cached = cached
        self.queue_draw()

    def _draw(self, _area: Gtk.DrawingArea, cr: cairo.Context, w: int, h: int) -> None:
        bw = w - 3.5
        bh = h - 2.0
        bx, by = 0.75, 1.0
        r = 3.0
        active = self._connected and self._level is not None
        outline_alpha = (0.30 if self._cached else 0.48) if active else 0.24
        ink = 0.11 if self._light else 1.0

        cr.set_source_rgba(ink, ink, ink, outline_alpha)
        cr.set_line_width(1.0)
        _rounded_rect(cr, bx, by, bw, bh, r)
        cr.stroke()
        _rounded_rect(cr, bx + bw + 1.0, h / 2 - 2.1, 1.8, 4.2, 0.9)
        cr.fill()

        if active and self._level is not None and 0 <= self._level <= 100:
            fa = 0.42 if self._cached else 0.95
            if self._charging and not self._cached:
                fill = (0.19, 0.80, 0.34, fa)
            elif self._level <= 15:
                fill = (0.98, 0.24, 0.20, fa)
            elif self._level <= 30:
                fill = (0.96, 0.72, 0.04, fa)
            elif self._light:
                fill = (0.14, 0.14, 0.16, fa * 0.86)
            else:
                fill = (0.96, 0.96, 0.98, fa)

            pad = 1.8
            max_fw = bw - pad * 2
            fw = max(1.5, max_fw * (self._level / 100.0)) if self._level > 0 else 0.0
            if fw > 0:
                cr.set_source_rgba(*fill)
                _rounded_rect(cr, bx + pad, by + pad, fw, bh - pad * 2, 1.5)
                cr.fill()

            if self._charging and not self._cached:
                cr.save()
                cr.translate(bx + bw / 2, h / 2)
                cr.set_source_rgba(1, 1, 1, 0.95) if self._light else cr.set_source_rgba(0.10, 0.10, 0.12, 0.92)
                cr.move_to(0.8, -3.5)
                cr.line_to(-2.2, 0.4)
                cr.line_to(-0.1, 0.4)
                cr.line_to(-0.8, 3.5)
                cr.line_to(2.2, -0.4)
                cr.line_to(0.1, -0.4)
                cr.close_path()
                cr.fill()
                cr.restore()


class ModeGlyph(Gtk.DrawingArea):
    """Monochrome SF-style vector icons for AirPods Noise Control modes."""

    def __init__(self, mode_id: int, size: int = 20) -> None:
        super().__init__()
        self._mode = mode_id
        self._active = False
        self._sensitive = True
        self._light = False
        self.set_content_width(size)
        self.set_content_height(size)
        self.set_draw_func(self._draw)

    def set_light(self, light: bool) -> None:
        self._light = light
        self.queue_draw()

    def set_state(self, active: bool, sensitive: bool) -> None:
        self._active = active
        self._sensitive = sensitive
        self.queue_draw()

    def _draw(self, _area: Gtk.DrawingArea, cr: cairo.Context, w: int, h: int) -> None:
        cx, cy = w / 2, h / 2
        if self._active:
            cr.set_source_rgba(1.0, 1.0, 1.0, 1.0)
        elif self._light:
            cr.set_source_rgba(0.11, 0.11, 0.12, 0.82 if self._sensitive else 0.30)
        else:
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.86 if self._sensitive else 0.36)

        cr.set_line_cap(cairo.LINE_CAP_ROUND)
        cr.set_line_join(cairo.LINE_JOIN_ROUND)
        cr.set_line_width(1.6)

        if self._mode == MODE_OFF:
            cr.arc(cx, cy, 6.2, 0, math.pi * 2)
            cr.stroke()
            cr.arc(cx, cy, 1.8, 0, math.pi * 2)
            cr.fill()
        elif self._mode == MODE_ANC:
            cr.arc(cx, cy, 6.2, 0, math.pi * 2)
            cr.stroke()
            cr.move_to(cx - 2.8, cy + 2.8)
            cr.line_to(cx + 2.8, cy - 2.8)
            cr.stroke()
            cr.set_line_width(1.2)
            cr.arc(cx, cy, 3.0, math.pi * 0.25, math.pi * 0.75)
            cr.stroke()
        elif self._mode == MODE_TRANSPARENCY:
            cr.arc(cx - 3.6, cy, 1.6, 0, math.pi * 2)
            cr.fill()
            for rad in (4.5, 7.6):
                cr.arc(cx - 3.6, cy, rad, -0.68, 0.68)
                cr.stroke()
        elif self._mode == MODE_ADAPTIVE:
            bars = [(-5.4, 3.0), (-2.7, 6.4), (0.0, 4.4), (2.7, 7.0), (5.4, 3.0)]
            cr.set_line_width(1.8)
            for dx, half in bars:
                cr.move_to(cx + dx, cy - half)
                cr.line_to(cx + dx, cy + half)
                cr.stroke()


class MicLevelBar(Gtk.DrawingArea):
    """Smooth minimal macOS-style audio input meter bar with peak marker."""

    def __init__(self) -> None:
        super().__init__()
        self.set_content_height(7)
        self.set_hexpand(True)
        self._level = 0.0
        self._peak = 0.0
        self._active = False
        self._muted = False
        self._light = False
        self.set_draw_func(self._draw)

    def set_light(self, light: bool) -> None:
        self._light = light
        self.queue_draw()

    def set_level(self, level: float, active: bool = True, muted: bool = False) -> None:
        val = max(0.0, min(1.0, float(level)))
        self._level = val
        if val >= self._peak:
            self._peak = val
        else:
            self._peak = max(val, self._peak - 0.04)
        self._active = active
        self._muted = muted
        self.queue_draw()

    def _draw(self, _area: Gtk.DrawingArea, cr: cairo.Context, w: int, h: int) -> None:
        r = h / 2.0
        if self._light:
            cr.set_source_rgba(0, 0, 0, 0.08)
        else:
            cr.set_source_rgba(1, 1, 1, 0.10)
        _rounded_rect(cr, 0, 0, w, h, r)
        cr.fill()
        if not self._active or self._muted or self._level <= 0.01:
            return
        fw = max(h, w * self._level)
        if self._level > 0.82:
            cr.set_source_rgba(1.0, 0.27, 0.23, 0.96)
        elif self._level > 0.58:
            cr.set_source_rgba(0.96, 0.72, 0.04, 0.96)
        else:
            cr.set_source_rgba(0.19, 0.80, 0.34, 0.96)
        _rounded_rect(cr, 0, 0, fw, h, r)
        cr.fill()

        if self._peak > 0.08:
            px = min(w - 2.0, w * self._peak)
            if self._light:
                cr.set_source_rgba(0.12, 0.12, 0.14, 0.55)
            else:
                cr.set_source_rgba(1, 1, 1, 0.65)
            _rounded_rect(cr, px - 1.0, 0.5, 2.0, h - 1.0, 1.0)
            cr.fill()
