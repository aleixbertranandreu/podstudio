"""Animated pictures for the README, as self-contained SVGs.

python3 art/readme.py    (needs Pillow, fonttools and brotli)

GitHub shows SVGs as images: CSS and SMIL animation run, scripts and external
files don't. So pictures and a subset of Inter are embedded in every file.
"""
import base64
import io
import math
import random
import string
from pathlib import Path

from fontTools import subset
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs/readme"
DEVICES = ROOT / "apps/desktop/src/assets/devices"
INTER = ROOT / "apps/desktop/node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2"

THEMES = {
    "dark": dict(card="#161b22", edge="#ffffff14", raised="#ffffff0d", fill="#ffffff14", thumb="#ffffff2b",
                 fg="#f0f0f2", fg2="#a5a8b0", fg3="#6e727b", accent="#4a94ff", ok="#32d74b", app="#1c1c1e", wave="#8b919c", shadow="#00000080"),
    "light": dict(card="#f6f8fa", edge="#0000001a", raised="#ffffff", fill="#0000000d", thumb="#ffffff",
                  fg="#19191b", fg2="#5c5f66", fg3="#868a92", accent="#2370e8", ok="#1f9d3c", app="#ffffff", wave="#8a909b", shadow="#00000026"),
}


def font():
    opts = subset.Options(flavor="woff2", layout_features=["kern", "tnum", "calt"])
    f = subset.load_font(str(INTER), opts)
    s = subset.Subsetter(opts)
    s.populate(text=string.ascii_letters + string.digits + " .,:%$+-−'’·~/_")
    s.subset(f)
    buf = io.BytesIO()
    subset.save_font(f, buf, opts)
    return base64.b64encode(buf.getvalue()).decode()


FONT = font()
_cache = {}


def picture(name, height):
    """(data URI, width) of a device picture, at twice the size it's drawn."""
    if (name, height) not in _cache:
        im = Image.open(DEVICES / f"{name}.webp")
        im = im.resize((round(im.width * height * 2 / im.height), round(height * 2)), Image.LANCZOS)
        buf = io.BytesIO()
        im.save(buf, "WEBP", quality=86, method=6)
        _cache[name, height] = "data:image/webp;base64," + base64.b64encode(buf.getvalue()).decode(), im.width / 2
    return _cache[name, height]


def device(name, cx, bottom, height, flip=False, extra=""):
    uri, w = picture(name, height)
    t = f"translate({cx} {bottom - height})" + (" scale(-1 1)" if flip else "")
    return f'<g transform="{t}"><image href="{uri}" x="{-w / 2:.1f}" width="{w:.1f}" height="{height}" {extra}/></g>'


def keys(name, prop, stops):
    """@keyframes from [(percent, value)]."""
    return f"@keyframes {name}{{" + "".join(f"{p:g}%{{{prop}:{v}}}" for p, v in stops) + "}"


def svg(name, w, h, body, css, label, c, card=True):
    frame = f'<rect x=".5" y=".5" width="{w - 1}" height="{h - 1}" rx="14" fill="{c["card"]}" stroke="{c["edge"]}"/>' if card else ""
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img" aria-label="{label}">
<style>@font-face{{font-family:I;src:url(data:font/woff2;base64,{FONT});font-weight:100 900}}
text{{font-family:I,system-ui,sans-serif;fill:{c["fg"]};font-feature-settings:"tnum"}}.m{{text-anchor:middle}}.e{{text-anchor:end}}.s{{fill:{c["fg2"]}}}.b{{font-weight:600}}
.h{{font-weight:640;font-size:19px;letter-spacing:-.015em}}.p{{font-size:13.5px;fill:{c["fg2"]}}}.f{{transform-box:fill-box;transform-origin:center}}
{css}
@media (prefers-reduced-motion:reduce){{*{{animation-play-state:paused!important}}}}</style>
{frame}{body}</svg>'''


def battery(x, y, level, c, charging=False, cls=""):
    col = c["ok"] if charging else c["fg"]
    return (f'<g transform="translate({x - 29} {y})"><rect width="22" height="11" rx="3" fill="none" stroke="{c["fg3"]}"/>'
            f'<rect x="23" y="3.5" width="1.6" height="4" rx=".8" fill="{c["fg3"]}"/>'
            f'<rect class="{cls}" x="2" y="2" width="{18 * level / 100:.1f}" height="7" rx="1.6" fill="{col}"/>'
            f'<text class="b" x="30" y="9.6" font-size="11.5">{level}%</text></g>')


def trio(cx, bottom, c, spread=104, scale=1.0):
    out = [device("airpods_pro-bud", cx - spread, bottom, 72 * scale), device("airpods_pro-case", cx, bottom, 58 * scale),
           device("airpods_pro-bud", cx + spread, bottom, 72 * scale, flip=True),
           f'<circle cx="{cx}" cy="{bottom - 27 * scale:.1f}" r="1.6" fill="{c["ok"]}"/>']
    for dx, lvl, ch, name in ((-spread, 94, False, "Left"), (0, 82, True, "Case"), (spread, 96, False, "Right")):
        out += [battery(cx + dx, bottom + 11, lvl, c, ch), f'<text class="m s" x="{cx + dx}" y="{bottom + 38}" font-size="11.5">{name}</text>']
    return "".join(out)


PERSON = '<circle cx="12" cy="9.1" r="2.9"/><path d="M7.2 17.2a4.8 4.1 0 0 1 9.6 0Z"/>'
WL = "M5.1 8.6a7.6 7.6 0 0 0 0 6.8M2.1 6.6a11.6 11.6 0 0 0 0 10.8"
WR = "M18.9 8.6a7.6 7.6 0 0 1 0 6.8M21.9 6.6a11.6 11.6 0 0 1 0 10.8"
ICONS = [f'<g transform="translate(12 12) scale(1.35) translate(-12 -12)">{PERSON}</g>', PERSON + '<circle class="o" cx="12" cy="12" r="10"/>',
         PERSON + f'<path class="o" d="{WL}{WR}"/>', PERSON + f'<path class="o" d="M12 2a10 10 0 0 0 0 20{WR}"/>']


def modes(c):
    """The four noise control modes, and what each does to the sound around you."""
    T, n = 14, 4
    order = [("Off", "You hear the room as it is"), ("Cancellation", "The world goes quiet"),
             ("Transparency", "The world comes back in"), ("Adaptive", "Follows the noise around you")]

    def phases(values):
        out = []
        for i, v in enumerate(values):
            out += [(i * 25 + (4 if i else 0), v), (i * 25 + 25, v)]
        # Close the loop smoothly.
        out[-1] = (97, values[-1])
        return out + [(100, values[0])]

    ease = "cubic-bezier(.4,0,.1,1)"
    px, pw = 36, 372
    sx, sw = px + 18, (pw - 36) / 4
    css = [keys("thumb", "transform", phases([f"translateX({i * sw}px)" for i in range(n)])), f".thumb{{animation:thumb {T}s {ease} infinite}}",
           keys("inside", "transform", phases(["scaleY(1)", "scaleY(.05)", "scaleY(1)", "scaleY(.36)"])),
           f".inside{{transform-origin:0 0;animation:inside {T}s {ease} infinite}}",
           ".o{fill:none;stroke:currentColor;stroke-width:1.6;stroke-linecap:round}",
           "@keyframes w{0%,100%{transform:scaleY(.28)}50%{transform:scaleY(1)}}.w{animation:w 1.5s ease-in-out infinite}"]
    R = 112
    circ = 2 * math.pi * R
    css += [keys("ring", "stroke-dashoffset", phases([f"{circ:.0f}", "0", f"{circ:.0f}", f"{circ / 2:.0f}"])),
            f".ring{{stroke-dasharray:{circ:.0f};animation:ring {T}s {ease} infinite}}"]
    for i in range(n):
        on = [(0, 1 if i == 0 else 0)] if i == 0 else [(0, 0), (i * 25, 0), (i * 25 + 3, 1)]
        off = [(i * 25 + 24, 1), (min(i * 25 + 27, 99.5), 0)] + ([(97, 0), (100, 1)] if i == 0 else [(100, 0)])
        css += [keys(f"c{i}", "opacity", on + off), f".c{i}{{animation:c{i} {T}s linear infinite}}",
                keys(f"i{i}", "color", [(p, c["accent"] if v else c["fg2"]) for p, v in on + off]), f".i{i}{{animation:i{i} {T}s linear infinite}}"]

    b = [f'<g><rect x="{px}" y="36" width="{pw}" height="328" rx="12" fill="{c["app"]}" stroke="{c["edge"]}"/>',
         f'<text class="b" x="{px + 20}" y="68" font-size="17">AirPods Pro</text><text class="s" x="{px + 20}" y="87" font-size="12">AirPods Pro 3</text>',
         trio(px + pw / 2, 200, c, 112, 1.12),
         f'<rect x="{sx}" y="268" width="{pw - 36}" height="74" rx="9" fill="{c["fill"]}"/>',
         f'<rect class="thumb" x="{sx + 2}" y="270" width="{sw - 4}" height="70" rx="8" fill="{c["thumb"]}" style="filter:drop-shadow(0 1px 2px {c["shadow"]})"/>']
    for i, (name, _) in enumerate(order):
        x = sx + sw * (i + 0.5)
        b.append(f'<g class="i{i}" color="{c["fg2"]}"><g transform="translate({x - 14:.1f} 281) scale(1.17)" fill="currentColor">{ICONS[i]}</g></g>'
                 f'<text class="m" x="{x:.1f}" y="328" font-size="11.8" font-weight="520">{name}</text>')
    b.append("</g>")

    rnd = random.Random(7)
    cx, cy = 716, 172
    inner, outer = [], []
    for k in range(-24, 25):
        dx = k * 11
        if abs(dx) < 36:
            continue
        height = 22 + 74 * abs(math.sin(k * 0.55)) * (0.55 + 0.45 * rnd.random()) + 12 * rnd.random()
        fade = min(1, (270 - abs(dx)) / 70)
        delay = -(3 - abs(dx) / 150) - rnd.random() * 0.12
        bar = (f'<rect class="w" x="{dx - 2.4:.1f}" y="{-height / 2:.1f}" width="4.8" height="{height:.1f}" rx="2.4" '
               f'fill="{c["wave"]}" opacity="{fade:.2f}" style="animation-delay:{delay:.2f}s"/>')
        (inner if abs(dx) < R - 4 else outer).append(bar)
    b.append(f'<g transform="translate({cx} {cy})">{"".join(outer)}<g class="inside">{"".join(inner)}</g>'
             f'<circle r="{R}" fill="none" stroke="{c["fill"]}" stroke-width="2.5"/>'
             f'<circle class="ring" r="{R}" fill="none" stroke="{c["accent"]}" stroke-width="3" stroke-linecap="round" transform="rotate(90)"/>'
             f'<g transform="scale(4.6) translate(-12 -12.6)" fill="{c["fg"]}">{PERSON}</g></g>')
    for i, (name, line) in enumerate(order):
        b.append(f'<g class="c{i}" opacity="{int(i == 0)}"><text class="m" x="{cx}" y="332" font-size="22" font-weight="640" letter-spacing="-.015em">{name}</text>'
                 f'<text class="m s" x="{cx}" y="356" font-size="14.5">{line}</text></g>')
    return svg("modes", 1000, 400, "".join(b), "".join(css), "Noise control: Off, Cancellation, Transparency and Adaptive", c)


W, H = 492, 330
TITLE = lambda title, line: f'<text class="h" x="28" y="{H - 48}">{title}</text><text class="p" x="28" y="{H - 26}">{line}</text>'


def popup(c):
    T = 6
    spring = "cubic-bezier(.2,1.25,.35,1)"
    css = (keys("pop", "transform", [(0, "translateY(250px)"), (12, f"translateY(250px);animation-timing-function:{spring}"), (26, "translateY(0)"),
                                     (84, "translateY(0);animation-timing-function:cubic-bezier(.6,0,.9,.4)"), (93, "translateY(250px)"), (100, "translateY(250px)")])
           + f".pop{{animation:pop {T}s -2.4s infinite}}"
           + keys("grow", "transform", [(0, "scaleX(0)"), (24, "scaleX(0);animation-timing-function:cubic-bezier(.2,.8,.2,1)"), (42, "scaleX(1)"), (100, "scaleX(1)")])
           + f".grow{{transform-box:fill-box;transform-origin:left;animation:grow {T}s -2.4s infinite}}")
    body = (f'<defs><clipPath id="k"><rect width="{W}" height="{H - 84}" rx="14"/></clipPath></defs><g clip-path="url(#k)">'
            f'<g class="pop"><rect x="96" y="28" width="300" height="196" rx="14" fill="{c["app"]}" stroke="{c["edge"]}" style="filter:drop-shadow(0 10px 22px {c["shadow"]})"/>'
            f'<text class="b" x="116" y="58" font-size="15">AirPods Pro 3</text><text class="s" x="116" y="75" font-size="11.5">Nearby</text>'
            f'<path d="M371 48l9 9m0-9l-9 9" stroke="{c["fg2"]}" stroke-width="1.5" stroke-linecap="round"/>'
            + trio(246, 166, c, 90).replace('class="" x="2"', 'class="grow" x="2"') + "</g></g>")
    return svg("popup", W, H, body + TITLE("Open the case, see the battery", "It slides in, tells you, and leaves."), css, "A battery pop-up slides in when the case opens", c)


NOTE = '<path d="M-5 9.500a3.600 3 0 1 1-2-2.700V-10.500l13-3V6a3.600 3 0 1 1-2-2.700V-8.200l-9 2.100Z"/>'
PLAY = '<path d="M-5 -7.500v15a1 1 0 0 0 1.500.9L9 1a1.100 1.100 0 0 0 0-1.900L-3.500 -8.400A1 1 0 0 0-5 -7.500Z"/>'
PAUSE = '<rect x="-6.500" y="-8" width="4.600" height="16" rx="1.400"/><rect x="2" y="-8" width="4.600" height="16" rx="1.400"/>'


def handover(c):
    """The headphones go to whichever starts playing: the computer, the phone and back."""
    T, w, h = 8, 1000, 344
    to_phone, to_pc = 46, 95
    swap = lambda name, first, then: (keys(name, "opacity", [(0, first), (to_phone, first), (to_phone + 1.5, then), (to_pc, then), (to_pc + 1.5, first), (100, first)])
                                      + f".{name}{{animation:{name} {T}s linear infinite}}")
    left, right = "translate(-16px,0) rotate(-7deg)", "translate(16px,0) rotate(7deg)"
    up = "translate(0,-26px)"
    css = (keys("go", "transform", [(0, left), (to_phone, left + ";animation-timing-function:cubic-bezier(.5,0,.8,.6)"), (to_phone + 3, up + ";animation-timing-function:cubic-bezier(.2,.5,.2,1)"), (to_phone + 8, right),
                                    (to_pc - 3, right + ";animation-timing-function:cubic-bezier(.5,0,.8,.6)"), (to_pc, up + ";animation-timing-function:cubic-bezier(.2,.5,.2,1)"), (100, left)])
           + f".go{{transform-origin:752px 180px;animation:go {T}s linear infinite}}" + swap("pc", 1, 0) + swap("ph", 0, 1)
           + keys("pq", "transform", [(0, "none"), (to_phone, "none"), (to_phone + 2, "scaleY(.1)"), (to_pc, "scaleY(.1)"), (to_pc + 2, "none"), (100, "none")]) + f".pq{{animation:pq {T}s ease infinite}}"
           + keys("hq", "transform", [(0, "scaleY(.1)"), (to_phone, "scaleY(.1)"), (to_phone + 2, "none"), (to_pc, "none"), (to_pc + 2, "scaleY(.1)"), (100, "scaleY(.1)")]) + f".hq{{animation:hq {T}s ease infinite}}"
           + "@keyframes w{0%,100%{transform:scaleY(.3)}50%{transform:scaleY(1)}}.w{animation:w .9s ease-in-out infinite}")
    rnd = random.Random(5)

    def player(x, y, n, on, off, quiet):
        """A cover, what's playing, and its button."""
        half = (n * 9 - 5) / 2
        lit = "".join(f'<rect class="w" x="{i * 9 - half:.1f}" y="{-(k := 14 + 26 * rnd.random()) / 2:.1f}" width="5" height="{k:.1f}" rx="2.500" style="animation-delay:{-rnd.random():.2f}s"/>' for i in range(n))
        return (f'<g transform="translate({x} {y})"><g class="{quiet}" fill="{c["fg3"]}">{lit}</g><g class="{on}"><g class="{quiet}" fill="{c["accent"]}">{lit}</g></g>'
                f'<g transform="translate(0 46)"><circle r="17" fill="{c["fill"]}"/><g class="{on}"><circle r="17" fill="{c["accent"]}"/><g fill="#fff">{PAUSE}</g></g><g class="{off}" fill="{c["fg2"]}">{PLAY}</g></g></g>')

    cover = lambda x, y, size: f'<rect x="{x - size / 2}" y="{y - size / 2}" width="{size}" height="{size}" rx="8" fill="{c["fill"]}"/><g transform="translate({x} {y})" fill="{c["fg2"]}">{NOTE}</g>'
    line = f'fill="{c["app"]}" stroke="{c["fg3"]}" stroke-width="1.6"'
    body = (f'<rect x="418" y="62" width="232" height="190" rx="11" {line}/><path d="M396 260h276l-11 15a5 5 0 0 1-4 2H411a5 5 0 0 1-4-2Z" {line} stroke-linejoin="round"/>'
            f'<rect x="842" y="50" width="118" height="232" rx="22" {line}/><rect x="882" y="60" width="38" height="9" rx="4.500" fill="{c["fg3"]}"/>'
            + cover(534, 104, 48) + player(534, 162, 19, "pc", "ph", "pq") + cover(901, 114, 56) + player(901, 178, 9, "ph", "pc", "hq")
            + f'<text class="m s" x="534" y="308" font-size="13">Your Linux computer</text><text class="m s" x="901" y="308" font-size="13">Your iPhone</text>'
            + f'<g class="go">{device("airpods_pro-bud", 720, 222, 88)}{device("airpods_pro-bud", 784, 222, 88, flip=True)}</g>'
            + '<text class="h" x="36" y="150" style="font-size:32px">Press play.</text><text class="h" x="36" y="188" style="font-size:32px">They follow.</text>'
            + ''.join(f'<text class="p" x="36" y="{222 + k * 22}" style="font-size:15px">{l}</text>' for k, l in enumerate(("Your headphones stay connected to your", "computer and your iPhone, and go to the", "one you press play on. In about half a second."))))
    return svg("handover", w, h, body, css, "The headphones move between the computer and the iPhone, to whichever starts playing", c)


def tuned(c):
    """Transparency with its own settings for each ear."""
    T = 8
    a = [(0, 26), (18, 26), (30, 96), (52, 96), (64, 58), (88, 58), (100, 26)]
    b = [(0, 84), (24, 84), (38, 34), (58, 34), (72, 104), (90, 104), (100, 84)]
    ease = "cubic-bezier(.45,0,.15,1)"
    css, body = "@keyframes w{0%,100%{transform:scaleY(.45)}50%{transform:scaleY(1)}}.w{animation:w 1.200s ease-in-out infinite}", ""
    rnd = random.Random(9)
    for k, (cx, name, stops, flip) in enumerate(((140, "Left", a, False), (352, "Right", b, True))):
        css += (keys(f"k{k}", "transform", [(t, f"translateX({v}px)") for t, v in stops]) + f".k{k}{{animation:k{k} {T}s {ease} infinite}}"
                + keys(f"s{k}", "transform", [(t, f"scaleX({v / 124:.3f})") for t, v in stops]) + f".s{k}{{transform-box:fill-box;transform-origin:left;animation:s{k} {T}s {ease} infinite}}"
                + keys(f"l{k}", "transform", [(t, f"scaleY({.2 + v / 124 * .9:.2f})") for t, v in stops]) + f".l{k}{{animation:l{k} {T}s {ease} infinite}}")
        side = -1 if flip else 1
        bars = "".join(f'<rect class="w" x="{side * (44 + i * 9) - 2.200:.1f}" y="{-(q := (50 - i * 7) * (.7 + .3 * rnd.random())) / 2:.1f}" width="4.400" height="{q:.1f}" rx="2.200" fill="{c["accent"]}" opacity="{1 - i * .15:.2f}" style="animation-delay:{-rnd.random():.2f}s"/>' for i in range(5))
        x0 = cx - 62
        body += (device("airpods_pro-bud", cx - side * 12, 136, 100, flip=flip) + f'<g transform="translate({cx - side * 4} 74)"><g class="l{k}">{bars}</g></g>'
                 f'<rect x="{x0}" y="172" width="124" height="5" rx="2.500" fill="{c["fill"]}"/><rect class="s{k}" x="{x0}" y="172" width="124" height="5" rx="2.500" fill="{c["fg"]}"/>'
                 f'<g class="k{k}"><circle cx="{x0}" cy="174.500" r="9" fill="#fff" stroke="#0000001f" style="filter:drop-shadow(0 1px 2px #0005)"/></g>'
                 f'<text class="m s" x="{cx}" y="208" font-size="12">{name}</text>')
    return svg("tuned", W, H, body + TITLE("Transparency for each ear", "Loudness, tone and background noise, as you like them."), css, "Transparency tuned separately for the left and the right ear", c)


def light(c):
    """Opening the window from the tray, at the speed it really takes."""
    T, w, h, took = 5, 1000, 330, .35
    click = 30
    there = click + took / T * 100
    css = (keys("win", "opacity", [(0, 0), (there - .01, 0), (there, 1), (92, 1), (93, 0), (100, 0)]) + f".win{{animation:win {T}s linear infinite}}"
           + keys("run", "transform", [(0, "scaleX(0)"), (click, "scaleX(0)"), (there, "scaleX(1)"), (92, "scaleX(1)"), (92.1, "scaleX(0)"), (100, "scaleX(0)")])
           + f".run{{transform-box:fill-box;transform-origin:left;animation:run {T}s linear infinite}}"
           + keys("cur", "transform", [(0, "translate(-90px,120px)"), (6, "translate(-90px,120px);animation-timing-function:cubic-bezier(.3,0,.1,1)"), (24, "none"), (click - 1.5, "none"), (click, "scale(.86)"), (click + 2.5, "none"), (88, "none"), (100, "translate(-90px,120px)")])
           + f".cur{{transform-box:fill-box;animation:cur {T}s linear infinite}}"
           + keys("hit", "opacity", [(0, 0), (click - .1, 0), (click, 1), (92, 1), (93, 0), (100, 0)]) + f".hit{{animation:hit {T}s linear infinite}}")
    x0, x1 = 420, 964
    pod = '<path d="M-6 -7a4.200 4.200 0 0 1 4.200 4.200V7a1.700 1.700 0 0 1-3.400 0V.8A4.200 4.200 0 0 1-6 -7ZM6 -7a4.200 4.200 0 0 0-4.200 4.200V7a1.700 1.700 0 0 0 3.400 0V.8A4.200 4.200 0 0 0 6 -7Z"/>'
    body = (f'<rect x="{x0}" y="32" width="{x1 - x0}" height="30" rx="8" fill="{c["fill"]}"/><text class="s" x="{x0 + 14}" y="51.500" font-size="12">14:07</text>'
            f'<rect class="hit" x="897" y="35" width="30" height="24" rx="6" fill="{c["thumb"]}"/><g transform="translate(912 47)" fill="{c["fg"]}">{pod}</g>'
            f'<circle cx="884" cy="47" r="3.500" fill="{c["fg3"]}"/><circle cx="868" cy="47" r="3.500" fill="{c["fg3"]}"/><circle cx="944" cy="47" r="3.500" fill="{c["fg3"]}"/>'
            f'<g class="win"><rect x="654" y="74" width="310" height="224" rx="13" fill="{c["app"]}" stroke="{c["edge"]}" style="filter:drop-shadow(0 8px 18px {c["shadow"]})"/>'
            f'<text class="b" x="674" y="102" font-size="15">AirPods Pro</text>{trio(809, 190, c, 92, .92)}'
            f'<rect x="672" y="244" width="274" height="38" rx="8" fill="{c["fill"]}"/><rect x="741" y="246" width="67" height="34" rx="7" fill="{c["thumb"]}"/>'
            + "".join(f'<g transform="translate({706 + k * 68.500 - 10:.1f} 253) scale(.84)" fill="{col}" color="{col}">{icon}</g>' for k, icon in enumerate(ICONS) for col in (c["accent"] if k == 1 else c["fg2"],)) + "</g>"
            f'<g transform="translate({x0} 160)"><text class="b" x="0" y="0" font-size="30" letter-spacing="-.6">0.35 s</text><text class="s" x="0" y="24" font-size="13">to open, at real speed</text>'
            f'<rect x="0" y="42" width="196" height="5" rx="2.500" fill="{c["fill"]}"/><rect class="run" x="0" y="42" width="196" height="5" rx="2.500" fill="{c["accent"]}"/></g>'
            f'<g class="cur"><path d="M915 50v17.500l4.300-3.900 2.900 6.600 3-1.300-2.900-6.500 5.700-.5Z" fill="#fff" stroke="#000" stroke-width="1.200" stroke-linejoin="round"/></g>'
            '<text class="h" x="36" y="124" style="font-size:32px">Rust inside.</text><text class="h" x="36" y="162" style="font-size:32px">You won’t notice it.</text>'
            '<text class="p" x="36" y="198" style="font-size:15px">An 8 MB download, 87 MB of memory in the</text><text class="p" x="36" y="220" style="font-size:15px">tray, and no window until you want one.</text>')
    css += ".o{fill:none;stroke:currentColor;stroke-width:1.6;stroke-linecap:round}"
    return svg("light", w, h, body, css, "The window opens 0.35 seconds after clicking the tray icon", c)


def heart(c):
    """The pulse card, measuring."""
    T, red = 10, "#ff5c7c" if c is THEMES["dark"] else "#d42a55"
    beat = [68, 69, 71, 70, 72, 76, 81, 88, 93, 96, 95, 92, 90, 85, 80, 77, 74, 73, 71, 72, 70, 69, 71, 70, 72]
    x = lambda i: 84 + i * 322 / (len(beat) - 1)
    y = lambda v: 176 - (v - 66) * 1.75
    path = "M" + "L".join(f"{x(i):.1f} {y(v):.1f}" for i, v in enumerate(beat))
    shown = [(0, 68), (6, 76), (8, 88), (10, 95), (13, 85), (16, 74), (20, 70)]
    css = (keys("draw", "transform", [(0, "translateX(-340px)"), (88, "none"), (100, "none")]) + f".draw{{animation:draw {T}s linear infinite}}"
           + "@keyframes hb{0%,45%,100%{transform:scale(1)}15%{transform:scale(1.18)}}.hb{animation:hb .8s ease-in-out infinite}")
    numbers = []
    for k, (i, v) in enumerate(shown):
        a = i * 88 / (len(beat) - 1)
        b = shown[k + 1][0] * 88 / (len(beat) - 1) if k + 1 < len(shown) else 100
        stops = ([(0, 1)] if k == 0 else [(0, 0), (a, 0), (a + .1, 1)]) + [(b, 1)] + ([(b + .1, 0), (100, 0)] if b < 100 else [])
        css += keys(f"v{k}", "opacity", stops) + f".v{k}{{animation:v{k} {T}s linear infinite}}"
        numbers.append(f'<text class="b v{k}" x="120" y="81" font-size="30" letter-spacing="-.6" opacity="{int(k == len(shown) - 1)}">{v}</text>')
    body = (f'<rect x="60" y="34" width="370" height="176" rx="12" fill="{c["app"]}" stroke="{c["edge"]}"/>'
            f'<path class="hb f" d="M96 82.500c-6-4.600-11-8.700-11-14.100a6 6 0 0 1 11-3.300a6 6 0 0 1 11 3.300c0 5.400-5 9.500-11 14.100Z" fill="{red}"/>'
            + "".join(numbers) + f'<text class="s" x="163" y="81" font-size="13">bpm</text>'
            f'<path d="M84 {y(77):.1f}H406" stroke="{c["fill"]}" stroke-width="1.5"/>'
            f'<clipPath id="d"><rect class="draw" x="76" y="96" width="340" height="100"/></clipPath>'
            f'<path clip-path="url(#d)" d="{path}" fill="none" stroke="{red}" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>')
    return svg("heart", W, H, body + TITLE("Your heart rate, live", "Measured by your AirPods Pro 3. It never leaves the app."), css, "The heart rate card measuring", c)


def ear(c):
    T = 6
    move = "cubic-bezier(.45,0,.15,1)"
    out, back = 30, 72
    css = (keys("bud", "transform", [(0, "none"), (out - 9, "none"), (out + 3, "translate(-54px,16px) rotate(-22deg)"), (back - 9, "translate(-54px,16px) rotate(-22deg)"), (back + 3, "none"), (100, "none")])
           + f".bud{{transform-origin:150px 90px;animation:bud {T}s {move} infinite}}"
           + keys("play", "opacity", [(0, 1), (out, 1), (out + .1, 0), (back, 0), (back + .1, 1), (100, 1)]) + f".play{{animation:play {T}s linear infinite}}"
           + keys("stop", "opacity", [(0, 0), (out, 0), (out + .1, 1), (back, 1), (back + .1, 0), (100, 0)]) + f".stop{{animation:stop {T}s linear infinite}}"
           + keys("bar", "transform", [(0, "scaleX(.22)"), (out, "scaleX(.45)"), (back, "scaleX(.45)"), (100, "scaleX(.68)")])
           + f".bar{{transform-box:fill-box;transform-origin:left;animation:bar {T}s linear infinite}}"
           + keys("quiet", "transform", [(0, "none"), (out - 1, "none"), (out + 3, "scaleY(.12)"), (back - 1, "scaleY(.12)"), (back + 3, "none"), (100, "none")])
           + f".quiet{{animation:quiet {T}s ease infinite}}@keyframes w{{0%,100%{{transform:scaleY(.3)}}50%{{transform:scaleY(1)}}}}.w{{animation:w .9s ease-in-out infinite}}")
    rnd = random.Random(3)
    bars = "".join(f'<rect class="w" x="{i * 9}" y="{-(h := 14 + 30 * rnd.random()) / 2:.1f}" width="4.4" height="{h:.1f}" rx="2.2" fill="{c["accent"]}" style="animation-delay:{-rnd.random():.2f}s"/>' for i in range(22))
    body = (f'<g class="bud">{device("airpods_pro-bud", 126, 202, 148)}</g>'
            f'<g transform="translate(236 92)"><g class="quiet">{bars}</g></g>'
            f'<rect x="236" y="138" width="196" height="4" rx="2" fill="{c["fill"]}"/><rect class="bar" x="236" y="138" width="196" height="4" rx="2" fill="{c["fg"]}"/>'
            f'<g transform="translate(334 180)" fill="{c["fg"]}"><g class="play"><rect x="-8" y="-10" width="5.5" height="20" rx="1.6"/><rect x="2.5" y="-10" width="5.5" height="20" rx="1.6"/></g>'
            f'<path class="stop" opacity="0" d="M-6 -9.4v18.8a1.2 1.2 0 0 0 1.8 1L11 1a1.2 1.2 0 0 0 0-2L-4.2-10.400a1.200 1.200 0 0 0-1.800 1Z"/>'
            f'<path d="M-46 -8v16l-13-8ZM-33 -8v16l-13-8ZM46 -8v16l13-8ZM33 -8v16l13-8Z" opacity=".55"/></g>')
    return svg("ear", W, H, body + TITLE("Take one out, the music waits", "Put it back in and it carries on."), css, "Music pauses when an earbud is taken out and resumes when it goes back", c)


def equalizer(c):
    T = 9
    presets = [("Flat", [0, 0, 0, 0, 0]), ("Bass", [5, 3, 0, .5, 1]), ("Vocal", [-1.5, .5, 3.5, 2.5, .5]), ("Night", [3, 1.5, 0, -1.5, -2.5])]
    xs = [74 + i * 86 for i in range(5)]
    y = lambda db: 126 - db * 12
    n = len(presets)

    def curve(v):
        p = [(28, y(v[0]))] + [(x, y(d)) for x, d in zip(xs, v)] + [(W - 28, y(v[-1]))]
        d = f"M{p[0][0]} {p[0][1]:.1f}"
        for (x0, y0), (x1, y1) in zip(p, p[1:]):
            m = (x0 + x1) / 2
            d += f"C{m:.1f} {y0:.1f} {m:.1f} {y1:.1f} {x1} {y1:.1f}"
        return d

    seq = [i for i in range(n) for _ in (0, 1)] + [0]
    times = ";".join(f"{(i // 2 + (.78 if i % 2 else 0)) / n:.4f}" for i in range(2 * n)) + ";1"
    splines = ";".join(["0 0 1 1" if i % 2 == 0 else ".5 0 .1 1" for i in range(2 * n)])

    def anim(attr, value):
        vals = ";".join(value(presets[i][1]) for i in seq)
        return f'<animate attributeName="{attr}" dur="{T}s" repeatCount="indefinite" calcMode="spline" keyTimes="{times}" keySplines="{splines}" values="{vals}"/>'

    area = lambda v: curve(v) + f"V196H28Z"
    body = [f'<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop stop-color="{c["accent"]}" stop-opacity=".28"/><stop offset="1" stop-color="{c["accent"]}" stop-opacity="0"/></linearGradient></defs>',
            f'<path d="M28 {y(0)}H{W - 28}" stroke="{c["fill"]}" stroke-width="1.5"/>',
            f'<path d="{area(presets[0][1])}" fill="url(#g)">{anim("d", area)}</path>',
            f'<path d="{curve(presets[0][1])}" fill="none" stroke="{c["accent"]}" stroke-width="3" stroke-linecap="round">{anim("d", curve)}</path>']
    for i, x in enumerate(xs):
        body.append(f'<circle cx="{x}" cy="{y(0)}" r="8" fill="#fff" stroke="#0000001f" style="filter:drop-shadow(0 1px 2px #0005)">{anim("cy", lambda v, i=i: f"{y(v[i]):.1f}")}</circle>'
                    f'<text class="m s" x="{x}" y="216" font-size="11.5">{["60 Hz", "230 Hz", "910 Hz", "3.6 kHz", "14 kHz"][i]}</text>')
    css = ""
    for i, (name, _) in enumerate(presets):
        a, b = i * 100 / n, (i + 1) * 100 / n
        stops = ([(0, 1)] if i == 0 else [(0, 0), (a - 3, 0), (a, 1)]) + [(b - 5, 1), (b - 2, 0)] + ([(97, 0), (100, 1)] if i == 0 else [(100, 0)])
        css += keys(f"n{i}", "opacity", stops) + f".n{i}{{animation:n{i} {T}s linear infinite}}"
        body.append(f'<text class="b n{i}" x="28" y="42" font-size="14" opacity="{int(i == 0)}">{name}</text>')
    return svg("equalizer", W, H, "".join(body) + TITLE("An equalizer you can hear", "Runs in PipeWire, only on your headphones."), css, "Equalizer moving between presets", c)


def mic(c):
    """Turning the microphone on: call mode loses the music, PodStudio doesn't."""
    T, w, h = 8, 1000, 330
    on, off = 30, 92
    fade = lambda name, before, after: (keys(name, "opacity", [(0, before), (on, before), (on + 3, after), (off, after), (off + 3, before), (100, before)])
                                        + f".{name}{{animation:{name} {T}s linear infinite}}")
    css = (keys("lost", "transform", [(0, "none"), (on, "none"), (on + 4, "scaleY(.05)"), (off, "scaleY(.05)"), (off + 4, "none"), (100, "none")])
           + f".lost{{animation:lost {T}s ease infinite}}"
           + keys("dull", "transform", [(0, "none"), (on, "none"), (on + 4, "scaleY(.42)"), (off, "scaleY(.42)"), (off + 4, "none"), (100, "none")])
           + f".dull{{animation:dull {T}s ease infinite}}" + fade("idle", 1, 0) + fade("live", 0, 1)
           + "@keyframes w{0%,100%{transform:scaleY(.35)}50%{transform:scaleY(1)}}.w{animation:w 1.1s ease-in-out infinite}")
    rnd = random.Random(11)
    n, gap, x0 = 46, 11.2, 440

    def lane(cy, colour, falls):
        groups = {"dull": [], "lost": []}
        for i in range(n):
            size = (18 + 48 * abs(math.sin(i * .7 + 1)) * (.5 + .5 * rnd.random())) * (1 - .35 * i / n)
            groups["dull" if i < 15 else "lost"].append(
                f'<rect class="w" x="{i * gap:.1f}" y="{-size / 2:.1f}" width="5" height="{size:.1f}" rx="2.5" style="animation-delay:{-rnd.random() * 1.1:.2f}s"/>')
        bars = "".join(f'<g class="{k if falls else ""}">{"".join(v)}</g>' for k, v in groups.items())
        return f'<g transform="translate({x0} {cy})" fill="{colour}">{bars}</g>'

    def label(y, name, usual, talking):
        return (f'<text class="b" x="{x0}" y="{y}" font-size="14">{name}</text>'
                f'<text class="e s idle" x="{x0 + n * gap - 6:.0f}" y="{y}" font-size="13">{usual}</text>'
                f'<text class="e s live" x="{x0 + n * gap - 6:.0f}" y="{y}" font-size="13" opacity="0">{talking}</text>')

    glyph = '<rect x="-7" y="-19" width="14" height="25" rx="7"/><path d="M-13 -2a13 13 0 0 0 26 0M0 11v8M-7 19h14" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"/>'
    body = (f'<g transform="translate(76 92)"><circle r="40" fill="{c["fill"]}"/><g class="idle" fill="{c["fg2"]}" color="{c["fg2"]}">{glyph}</g>'
            f'<g class="live" opacity="0"><circle r="40" fill="{c["accent"]}"/><g fill="#fff" color="#fff">{glyph}</g></g></g>'
            f'<text class="b idle" x="134" y="98" font-size="15">Microphone off</text><text class="b live" x="134" y="98" font-size="15" opacity="0">You\'re talking</text>'
            f'<text class="h" x="36" y="194" style="font-size:27px">Talk without losing</text><text class="h" x="36" y="226" style="font-size:27px">the sound</text>'
            f'<text class="p" x="36" y="260" style="font-size:14.5px">The AirPods microphone, in every app,</text><text class="p" x="36" y="281" style="font-size:14.5px">while your music stays in stereo.</text>'
            + label(54, "Usual Bluetooth", "Stereo", "Mono, call quality") + lane(104, c["wave"], True)
            + f'<path d="M{x0} 168H{x0 + n * gap - 6:.0f}" stroke="{c["fill"]}" stroke-width="1.5"/>'
            + label(204, "PodStudio", "Stereo", "Stereo") + lane(254, c["accent"], False))
    return svg("mic", w, h, body, css, "When the microphone turns on, usual Bluetooth drops to call quality and PodStudio stays in stereo", c)


def terminal(c):
    T = 9
    lines = [("podstudio anc", 6), ("podstudio transparency", 30), ("podstudio toggle", 56)]
    done = [("# noise cancellation on", 17), ("# hear what's around you", 46), ("# open the window", 69)]
    ch = 9.03
    css, body = "text.t{font-family:'JetBrains Mono',ui-monospace,'SF Mono','Cascadia Mono',Menlo,Consolas,monospace;font-size:15px}", []
    body.append(f'<rect x="28" y="28" width="{W - 56}" height="196" rx="10" fill="{c["app"]}" stroke="{c["edge"]}"/>')
    for i, ((cmd, at), (res, shown)) in enumerate(zip(lines, done)):
        yy = 66 + i * 54
        w = len(cmd) * ch
        end = at + len(cmd) * 0.62
        css += (keys(f"t{i}", "width", [(0, "0"), (at, f"0;animation-timing-function:steps({len(cmd)})"), (end, f"{w:.0f}px"), (97, f"{w:.0f}px"), (97.1, "0"), (100, "0")])
                + f".t{i}{{animation:t{i} {T}s linear infinite}}"
                + keys(f"r{i}", "opacity", [(0, 0), (shown, 0), (shown + 1.5, 1), (96, 1), (97, 0), (100, 0)]) + f".r{i}{{animation:r{i} {T}s linear infinite}}")
        body.append(f'<clipPath id="t{i}"><rect class="t{i}" x="66" y="{yy - 16}" width="{w:.0f}" height="24"/></clipPath>'
                    f'<text class="t" x="48" y="{yy}" style="fill:{c["accent"]}">$</text>'
                    f'<text class="t" x="66" y="{yy}" clip-path="url(#t{i})" textLength="{w:.0f}">{cmd}</text>'
                    f'<g class="r{i}"><text class="t" x="48" y="{yy + 22}" style="fill:{c["fg2"]};font-size:13px">{res}</text></g>')
    return svg("terminal", W, H, "".join(body) + TITLE("Made for your keyboard", "A CLI for Waybar, Hyprland and scripts."), css, "Commands: podstudio anc, transparency, toggle", c)


def spatial(c):
    """Seen from above: the head turns and the speakers stay where they were."""
    T, w, h = 9, 1000, 330
    look = [(0, 0), (12, 0), (24, 46), (40, 46), (56, -46), (72, -46), (84, 0), (100, 0)]
    css = (keys("look", "transform", [(p, f"rotate({a}deg)") for p, a in look]) + f".look{{transform-origin:690px 232px;animation:look {T}s ease-in-out infinite}}"
           + "@keyframes out{0%{transform:translateY(-34px);opacity:0}25%,60%{opacity:1}100%{transform:translateY(34px);opacity:0}}.out{animation:out 1.8s linear infinite}")
    speaker = "".join(f'<path class="out" d="M{690 - r} 128q{r} {r * .55:.0f} {2 * r} 0" fill="none" stroke="{c["accent"]}" stroke-width="5" stroke-linecap="round" style="animation-delay:{-k * .6:.1f}s"/>' for k, r in enumerate((18, 18, 18)))
    speaker += (f'<rect x="650" y="16" width="80" height="50" rx="8" fill="{c["app"]}" stroke="{c["fg3"]}" stroke-width="1.6"/>'
                f'<path d="M662 66h56l10 13h-76Z" fill="{c["wave"]}"/>')
    head = (f'<path d="M676 168q14-28 28 0a66 66 0 1 1-28 0Z" fill="{c["wave"]}"/><path d="M641 212q49-30 98 0a55 55 0 1 1-98 0Z" fill="{c["fg3"]}"/>'
            f'<path d="M625 242v-20l-6-21M755 242v-20l6-21" fill="none" stroke="{c["shadow"]}" stroke-width="17" stroke-linecap="round" stroke-linejoin="round"/>'
            '<path d="M625 242v-20l-6-21M755 242v-20l6-21" fill="none" stroke="#fff" stroke-width="14" stroke-linecap="round" stroke-linejoin="round"/>')
    body = ("".join(f'<g transform="rotate({a} 690 232)">{speaker}</g>' for a in (-38, 38)) + f'<g class="look">{head}</g>'
            + '<text class="h" x="36" y="132" style="font-size:32px">Turn your head.</text><text class="h" x="36" y="170" style="font-size:32px">The speakers stay.</text>'
            + "".join(f'<text class="p" x="36" y="{204 + k * 22}" style="font-size:15px">{l}</text>' for k, l in enumerate(("Spatial Audio for any app. Your music comes", "from two speakers in front of you, and your", "AirPods feel you turn."))))
    return svg("spatial", w, h, body, css, "Seen from above, a head with earbuds turns while two speakers stay in place", c)


def family(c):
    """Every supported family drifting past."""
    items = [("airpods_pro-bud", 96, "AirPods Pro"), ("airpods_max-single", 118, "AirPods Max"), ("beats_fit-bud", 84, "Beats Fit Pro"),
             ("airpods_open-bud", 94, "AirPods 3 and 4"), ("beats_studio-single", 118, "Beats Studio"), ("airpods-bud", 98, "AirPods 1 and 2"),
             ("powerbeats_pro-bud", 98, "Powerbeats Pro"), ("beats_buds-bud", 78, "Beats Studio Buds"), ("beats_solo-single", 118, "Beats Solo"), ("beats_wired-single", 112, "Beats Flex")]
    step = 166
    total = step * len(items)
    row, defs = [], []
    for i, (name, h, label) in enumerate(items):
        x = step * (i + 0.5)
        row.append(f'<g class="up" style="animation-delay:{-i * .7:.1f}s">{device(name, x, 146, h)}</g><text class="m s" x="{x}" y="184" font-size="13">{label}</text>')
    css = (f"@keyframes go{{to{{transform:translateX(-{total}px)}}}}.go{{animation:go 40s linear infinite}}"
           "@keyframes up{0%,100%{transform:translateY(3px)}50%{transform:translateY(-4px)}}.up{animation:up 5s ease-in-out infinite}")
    body = (f'<defs><linearGradient id="v"><stop stop-color="#000"/><stop offset=".09" stop-color="#fff"/><stop offset=".91" stop-color="#fff"/><stop offset="1" stop-color="#000"/></linearGradient>'
            f'<mask id="q"><rect width="1000" height="210" fill="url(#v)"/></mask><g id="row">{"".join(row)}</g></defs>'
            f'<g mask="url(#q)"><g class="go"><use href="#row"/><use href="#row" x="{total}"/></g></g>')
    return svg("family", 1000, 210, body, css, "Supported families: " + ", ".join(i[2] for i in items), c, card=False)


OUT.mkdir(parents=True, exist_ok=True)
for theme, c in THEMES.items():
    for f in (modes, mic, handover, spatial, heart, tuned, light, popup, ear, equalizer, terminal, family):
        path = OUT / f"{f.__name__}-{theme}.svg"
        path.write_text(f(c))
        print(path.name, path.stat().st_size // 1024, "KB")
