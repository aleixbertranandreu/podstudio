#!/usr/bin/env python3
"""Makes ears.bin, how each direction sounds at an ear, from MIT's measurements of a KEMAR head.

    ears.py MIT_KEMAR_normal_pinna.sofa ../../podstudio-dsp/src/ears.bin

Needs libmysofa and numpy. For each direction, ears.bin has when the sound arrives (1/256 of a
sample) and a filter of TAPS samples at 48 kHz (32768 is 4.0), as little endian 16-bit integers.
Only the left ear: the right one is its mirror. The tone is corrected so that two speakers in
front of you change the music as little as possible.
"""
import ctypes as C
import math
import sys

import numpy as np

RATE, N, TAPS, FRONT = 48000, 4096, 128, 30
AZIMUTHS, ELEVATIONS = range(0, 360, 5), range(-40, 91, 10)
freqs = np.fft.rfftfreq(N, 1 / RATE)


def measured(path):
    lib = C.CDLL("libmysofa.so.1")
    lib.mysofa_open.restype = C.c_void_p
    size, err = C.c_int(), C.c_int()
    sofa = lib.mysofa_open(path.encode(), C.c_float(RATE), C.byref(size), C.byref(err))
    if not sofa:
        raise SystemExit(f"can't read {path}: {err.value}")

    def ears(az, el):
        a, e = math.radians(az), math.radians(el)
        out = [(C.c_float * size.value)() for _ in range(2)]
        delays = C.c_float(), C.c_float()
        lib.mysofa_getfilter_float(
            C.c_void_p(sofa), C.c_float(1.4 * math.cos(e) * math.cos(a)),
            C.c_float(1.4 * math.cos(e) * math.sin(a)), C.c_float(1.4 * math.sin(e)),
            out[0], out[1], C.byref(delays[0]), C.byref(delays[1]))
        return np.array([out[0][:], out[1][:]])

    return ears


def smooth(mag, octaves):
    """Averages the power over a part of an octave around each frequency."""
    total = np.r_[0, np.cumsum(mag**2)]
    half = 2 ** (octaves / 2)
    lo = np.clip(np.floor(np.arange(len(mag)) / half).astype(int), 0, None)
    hi = np.clip(np.ceil(np.arange(len(mag)) * half).astype(int) + 1, None, len(mag))
    return np.sqrt((total[hi] - total[lo]) / (hi - lo))


def steady_ends(mag):
    """The measuring speaker had no bass, and there's little to trust at the very top."""
    mag = mag.copy()
    mag[freqs < 200] = mag[freqs >= 200][0]
    mag[freqs > 17000] = mag[freqs <= 17000][-1]
    return mag


def shortest(mag):
    """The filter with that response that sounds the soonest."""
    full = np.r_[np.log(mag), np.log(mag[-2:0:-1])]
    cep = np.fft.ifft(full).real
    cep[1:N // 2] *= 2
    cep[N // 2 + 1:] = 0
    h = np.fft.ifft(np.exp(np.fft.fft(cep))).real[:TAPS]
    h[-32:] *= np.cos(np.linspace(0, math.pi / 2, 32)) ** 2
    return h


def arrives(h):
    """When it gets there: the first moment over a tenth of the peak, between samples."""
    fine = np.fft.irfft(np.fft.rfft(h, N), N * 8)
    return np.argmax(np.abs(fine) > np.abs(fine).max() * 0.1) / 8


def main(source, target):
    ears = measured(source)
    # Both ears of the mannequin, averaged, so that left and right match.
    raw = {}
    for el in ELEVATIONS:
        for az in AZIMUTHS:
            here, mirror = ears(az, el)[0], ears(-az % 360, el)[1]
            raw[az, el] = here, mirror
    mags = {d: steady_ends(smooth(np.sqrt(sum(np.abs(np.fft.rfft(h, N)) ** 2 for h in pair) / 2), 1 / 6))
            for d, pair in raw.items()}
    times = {d: sum(map(arrives, pair)) / 2 for d, pair in raw.items()}

    # What two speakers in front give of what they share, and of what they don't.
    near, far = mags[FRONT, 0], mags[360 - FRONT, 0]
    lag = np.exp(-2j * math.pi * freqs * (times[360 - FRONT, 0] - times[FRONT, 0]) / RATE)
    middle, sides = np.abs(near + far * lag), np.abs(near - far * lag)
    tone = 1 / smooth(np.sqrt(0.65 * middle**2 + 0.35 * sides**2), 1 / 3)
    ref = tone[(freqs > 300) & (freqs < 3000)].mean()
    tone = ref * np.clip(tone / ref, 10 ** (-12 / 20), 10 ** (9 / 20))

    first = min(times.values())
    out = bytearray()
    for el in ELEVATIONS:
        for az in AZIMUTHS:
            h = np.round(shortest(mags[az, el] * tone) * 8192)
            assert np.abs(h).max() < 32768, "too loud for the format"
            out += np.array([round((times[az, el] - first) * 256), *h], "<i2").tobytes()
    open(target, "wb").write(out)
    print(len(out), "bytes, latest", round(max(times.values()) - first, 1), "samples")


main(*sys.argv[1:])
