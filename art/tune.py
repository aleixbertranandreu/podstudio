"""The website's tune, written here so there's no recording to license: python3 art/tune.py

Needs numpy, scipy and ffmpeg. Writes site/tune.ogg, a loop, and site/tracks.json, how loud each of its
four tracks is at every moment: the stripes on the page move with them.
"""
import base64
import json
import subprocess
from pathlib import Path

import numpy as np
from scipy.signal import butter, sosfilt

OUT = Path(__file__).resolve().parent.parent / "site/tune.ogg"
RATE = 48000
BEAT = 60 / 92
BARS = 8
LOOP = round(BARS * 4 * BEAT * RATE)
rng = np.random.default_rng(3)
mix = np.zeros((LOOP, 2))
echo = np.zeros((LOOP, 2))
DRUMS, CHORDS, LEAD, BASS = range(4)
tracks = np.zeros((4, LOOP))


def add(track, sound, at, pan=0.0, send=0.0):
    """Mix a mono sound in. Tails wrap round to the start, so the loop has no seam."""
    a = (pan + 1) * np.pi / 4
    i = (round(at * RATE) + np.arange(len(sound))) % LOOP
    both = sound[:, None] * [np.cos(a), np.sin(a)]
    np.add.at(mix, i, both)
    np.add.at(tracks[track], i, sound)
    if send:
        np.add.at(echo, i, both * send)


def env(length, attack, power=1.0):
    t = np.arange(round(length * RATE)) / RATE
    return np.minimum(1, t / attack) * np.exp(-6 * (t / length) ** power) * np.minimum(1, (length - t) / 0.01)


def band(x, kind, hz, order=2):
    return sosfilt(butter(order, hz, kind, fs=RATE, output="sos"), x)


def hz(note):
    return 440 * 2 ** ((note - 69) / 12)


def saw(f, n, phase):
    """Few harmonics, so nothing folds back."""
    t = np.arange(n) / RATE
    return sum(np.sin(2 * np.pi * f * k * t + phase * k) / k for k in range(1, 24) if f * k < 9000)


chords = [[57, 60, 64, 67, 71], [53, 57, 60, 64, 67], [48, 55, 60, 62, 64], [55, 59, 62, 64, 69]]
melody = [76, 0, 79, 0, 0, 74, 0, 72, 0, 71, 0, 0, 67, 0, 69, 0]

for bar in range(BARS):
    t0 = bar * 4 * BEAT
    chord = chords[bar % 4]
    n = round((4 * BEAT + 0.5) * RATE)
    t = np.arange(n) / RATE
    swell = np.minimum(1, t / 0.3) * np.clip((n / RATE - t) / 0.5, 0, 1)
    for i, note in enumerate(chord):
        for side in (-1, 1):
            f = hz(note) * 2 ** ((side * 7 + i) / 1200)
            add(CHORDS, band(saw(f, n, rng.random() * 6), "low", 1500 + 260 * (bar % 3)) * swell * 0.035, t0, side * 0.8)
    for b, length in ((0, 1.4), (1.5, 0.5), (2.5, 1.3)):
        e = env(length * BEAT + 0.15, 0.006, 2)
        x = np.arange(len(e)) / RATE
        f = hz(chord[0] - 12 if chord[0] > 50 else chord[0])
        add(BASS, (np.sin(2 * np.pi * f * x) + 0.25 * np.sin(4 * np.pi * f * x)) * e * 0.3, t0 + b * BEAT)
    for s in range(8):
        at = t0 + (s + (0.14 if s % 2 else 0)) * BEAT / 2
        side = 0.7 if s % 2 else -0.7
        e = env(0.5, 0.004)
        x = np.arange(len(e)) / RATE
        f = hz(chord[s * 3 % 5] + 12)
        add(LEAD, (np.sin(2 * np.pi * f * x) + 0.3 * np.sin(6 * np.pi * f * x) * e) * e * 0.12, at, side, 0.35)
        e = env(0.05 if s % 2 else 0.1, 0.001)
        add(DRUMS, band(rng.normal(size=len(e)), "high", 8000) * e * (0.06 if s % 2 else 0.09), at, -side * 0.6)
    for b in (0, 2.5):
        e = env(0.36, 0.002, 1.3)
        x = np.arange(len(e)) / RATE
        add(DRUMS, np.sin(2 * np.pi * (46 * x + 84 * 0.035 * (1 - np.exp(-x / 0.035)))) * e * 0.75, t0 + b * BEAT)
    for b in (1, 3):
        e = env(0.18, 0.001)
        x = rng.normal(size=len(e))
        add(DRUMS, (band(x, "band", [900, 3600]) * 0.34 + band(x, "high", 5200) * 0.16) * e, t0 + b * BEAT, 0.05, 0.06)
    if bar % 4 > 1 or bar > 3:
        for i, note in enumerate(melody):
            if note:
                e = env(0.7, 0.006)
                x = np.arange(len(e)) / RATE
                add(LEAD, (np.sin(2 * np.pi * hz(note) * x) + 0.18 * np.sin(4 * np.pi * hz(note) * x)) * e * 0.17, t0 + i * BEAT / 4, 0.12, 0.5)

# Echoes that jump from side to side.
step = round(BEAT * 0.75 * RATE)
for k in range(1, 7):
    e = echo if k % 2 else echo[:, ::-1]
    mix += np.roll(e, step * k, axis=0) * 0.55**k

mix = np.tanh(mix * 1.1)
mix *= 0.8 / np.abs(mix).max()
print("seconds %.2f, rms %.3f, stereo %.3f, step at the seam %.4f" % (LOOP / RATE, mix.std(), (mix[:, 0] - mix[:, 1]).std(), np.abs(mix[0] - mix[-1]).max()))
subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "f32le", "-ar", str(RATE), "-ac", "2", "-i", "-", "-c:a", "libopus", "-b:a", "112k", str(OUT)],
               input=mix.astype("<f4").tobytes(), check=True)
print(OUT.name, OUT.stat().st_size // 1024, "KB")

FPS = 60
frames = int(LOOP / RATE * FPS)
loud = np.stack([np.sqrt([np.mean(t[int(k * RATE / FPS):int((k + 1) * RATE / FPS)] ** 2) for k in range(frames)]) for t in tracks])
loud /= np.quantile(loud, 0.985, axis=1, keepdims=True)
data = [base64.b64encode((np.clip(t, 0, 1) * 255).astype("u1").tobytes()).decode() for t in loud]
OUT.with_name("tracks.json").write_text(json.dumps({"fps": FPS, "seconds": LOOP / RATE, "tracks": data}))
