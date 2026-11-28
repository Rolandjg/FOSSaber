#!/usr/bin/env python3
"""Generate the bundled demo map: assets/maps/jello_demo.zip.

Everything in it is our own: a synthesized track (kick, hats, bass, and a "bloop" on every note
so you can hear whether notes are in sync), a generated cover, and three difficulties that
exercise the loader:

  Easy    v2 schema (_notes, BPM change as a type-100 event)
  Normal  v3 schema (colorNotes, bpmEvents)
  Hard    v3 schema with bombs, walls, arcs and chains

The tempo changes from 120 to 150 BPM at beat 32 to exercise the BPM map.

Needs: Python 3.9+, numpy, and ffmpeg with libvorbis on PATH.
    python3 tools/make_demo_map.py
"""

import io
import json
import os
import struct
import subprocess
import sys
import tempfile
import wave
import zipfile
import zlib

import numpy as np

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "assets", "maps", "jello_demo.zip")

RATE = 44100
BPM_A, BPM_B, CHANGE_BEAT = 120.0, 150.0, 32
FIRST_NOTE_BEAT, LAST_BEAT = 4, 80
# Fixed date so regenerating gives a byte-identical zip.
ZIP_DATE = (2026, 1, 1, 0, 0, 0)


def beat_time(b):
    """Song time in seconds of beat b, across the one BPM change."""
    if b <= CHANGE_BEAT:
        return b * 60.0 / BPM_A
    return CHANGE_BEAT * 60.0 / BPM_A + (b - CHANGE_BEAT) * 60.0 / BPM_B


# ------------------------------------------------------------------ audio

def synth():
    """Render the whole track as mono float samples in -0.85..0.85."""
    length = beat_time(LAST_BEAT) + 2.5
    out = np.zeros(int(length * RATE) + RATE)
    rng = np.random.default_rng(7)

    def add(t, sig):
        """Mix sig into the output starting at t seconds (clipped at the end)."""
        i = int(round(t * RATE))
        out[i:i + len(sig)] += sig[: max(0, len(out) - i)]

    def env(n, attack, decay):
        """Linear attack, exponential decay envelope of n samples (times in seconds)."""
        t = np.arange(n) / RATE
        return np.minimum(t / attack, 1.0) * np.exp(-t / decay)

    def kick():
        """Sine kick with a fast pitch drop from ~155 Hz to 45 Hz."""
        n = int(0.35 * RATE)
        t = np.arange(n) / RATE
        freq = 45 + 110 * np.exp(-t / 0.04)
        return 0.9 * np.sin(2 * np.pi * np.cumsum(freq) / RATE) * env(n, 0.002, 0.12)

    def hat():
        """Short burst of high-passed noise."""
        n = int(0.06 * RATE)
        noise = rng.standard_normal(n)
        noise = np.diff(noise, prepend=0)  # crude high-pass
        return 0.12 * noise * env(n, 0.001, 0.015)

    def tone(freq, dur, amp, decay, harmonics=(1.0, 0.5, 0.25)):
        """Additive tone: harmonic k+1 at level harmonics[k]."""
        n = int(dur * RATE)
        t = np.arange(n) / RATE
        sig = sum(h * np.sin(2 * np.pi * freq * (k + 1) * t) for k, h in enumerate(harmonics))
        return amp * sig * env(n, 0.004, decay)

    def bloop(freq):
        """Pitch drops quickly: a soft, squishy "bloop"."""
        n = int(0.25 * RATE)
        t = np.arange(n) / RATE
        f = freq * (1 + 0.6 * np.exp(-t / 0.03))
        return 0.32 * np.sin(2 * np.pi * np.cumsum(f) / RATE) * env(n, 0.003, 0.08)

    roots = [55.0, 43.65, 65.41, 49.0]  # A1 F1 C2 G1, four beats each
    for b in range(LAST_BEAT + 1):
        t = beat_time(b)
        add(t, kick())
        add(beat_time(b + 0.5), hat())
        root = roots[(b // 4) % 4]
        add(t, tone(root, 0.45, 0.35, 0.18))
        add(beat_time(b + 0.5), tone(root * 2, 0.2, 0.12, 0.08))
        if b >= FIRST_NOTE_BEAT:
            # Red notes (even beats) bloop low, blue notes (odd beats) bloop high.
            add(t, bloop(root * (6 if b % 2 == 0 else 9)))
    # Final chord.
    end = beat_time(LAST_BEAT)
    for f in (220.0, 277.18, 329.63):
        add(end, tone(f, 2.0, 0.15, 0.6))

    out = out[: int(length * RATE)]
    out /= max(1e-9, np.abs(out).max()) / 0.85
    return out


def write_egg(samples, path):
    """Encode samples to Ogg Vorbis at path via a temp WAV and ffmpeg (bitexact, no metadata)."""
    with tempfile.TemporaryDirectory() as tmp:
        wav = os.path.join(tmp, "song.wav")
        with wave.open(wav, "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(RATE)
            w.writeframes((samples * 32767).astype("<i2").tobytes())
        subprocess.run(
            ["ffmpeg", "-loglevel", "error", "-y", "-i", wav, "-map_metadata", "-1", "-fflags", "+bitexact",
             "-c:a", "libvorbis", "-q:a", "4", "-f", "ogg", path],
            check=True,
        )


# ------------------------------------------------------------------ cover

def png(rgb):
    """Encode an HxWx3 uint8 array as PNG bytes (no filtering, no PIL needed)."""
    h, w, _ = rgb.shape
    raw = b"".join(b"\x00" + rgb[y].tobytes() for y in range(h))

    def chunk(kind, data):
        """One PNG chunk: length, type, data, CRC."""
        c = struct.pack(">I", len(data)) + kind + data
        return c + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def cover():
    """256 px cover: dark gradient with a red and a blue jelly cube."""
    n = 256
    y, x = np.mgrid[0:n, 0:n] / n
    img = np.zeros((n, n, 3))
    img[..., 0] = 0.05 + 0.15 * y
    img[..., 1] = 0.02
    img[..., 2] = 0.12 + 0.25 * (1 - y)

    def blob(cx, cy, r, color):
        """Composite a rounded "jelly cube" with a highlight onto img (coords in 0..1)."""
        d = np.maximum(np.abs(x - cx), np.abs(y - cy)) * 0.7 + np.hypot(x - cx, y - cy) * 0.3
        mask = np.clip((r - d) * 60, 0, 1)[..., None]
        shade = 0.75 + 0.25 * np.clip((cy - y) / r + 0.5, 0, 1)[..., None]
        img[:] = img * (1 - mask * 0.85) + np.array(color) * shade * mask * 0.85
        hl = np.clip((0.03 - np.hypot(x - (cx - r * 0.45), y - (cy - r * 0.45))) * 80, 0, 1)[..., None]
        img[:] = img * (1 - hl) + hl

    blob(0.34, 0.58, 0.2, (0.95, 0.15, 0.25))
    blob(0.66, 0.42, 0.2, (0.15, 0.45, 1.0))
    return png((np.clip(img, 0, 1) * 255).astype(np.uint8))


# ------------------------------------------------------------------ charts

# Beat Saber cut directions (0..8).
UP, DOWN, LEFT, RIGHT, UL, UR, DL, DR, ANY = range(9)


def easy_v2():
    """Easy, v2 schema: a note every 2 beats, alternating red/blue and down/up pairs."""
    notes = []
    for b in range(FIRST_NOTE_BEAT, LAST_BEAT, 2):
        red = (b // 2) % 2 == 0
        notes.append({"_time": b, "_lineIndex": 1 if red else 2, "_lineLayer": 0,
                      "_type": 0 if red else 1, "_cutDirection": DOWN if (b // 4) % 2 == 0 else UP})
    return {
        "_version": "2.6.0",
        "_notes": notes,
        "_obstacles": [],
        "_sliders": [],
        "_events": [{"_time": CHANGE_BEAT, "_type": 100, "_value": 0, "_floatValue": BPM_B}],
        "_waypoints": [],
    }


def v3(notes, bombs=(), walls=(), arcs=(), chains=()):
    """Wrap objects in a complete v3 difficulty file (with the BPM change)."""
    return {
        "version": "3.3.0",
        "bpmEvents": [{"b": 0, "m": BPM_A}, {"b": CHANGE_BEAT, "m": BPM_B}],
        "rotationEvents": [],
        "colorNotes": list(notes),
        "bombNotes": list(bombs),
        "obstacles": list(walls),
        "sliders": list(arcs),
        "burstSliders": list(chains),
        "waypoints": [],
        "basicBeatmapEvents": [],
        "colorBoostBeatmapEvents": [],
        "lightColorEventBoxGroups": [],
        "lightRotationEventBoxGroups": [],
        "lightTranslationEventBoxGroups": [],
        "basicEventTypesWithKeywords": {},
        "useNormalEventsAsCompatibleEvents": True,
    }


def note(b, x, y, c, d, a=0):
    """v3 colour note: beat, lane, row, colour (0 red, 1 blue), cut direction, angle offset."""
    return {"b": b, "x": x, "y": y, "c": c, "d": d, "a": a}


def normal_v3():
    """Normal, v3 schema: a note every beat."""
    # Red on even beats, blue on odd beats (matches the low/high bloops), swinging down then up.
    notes = []
    for b in range(FIRST_NOTE_BEAT, LAST_BEAT):
        red = b % 2 == 0
        down = (b // 2) % 2 == 0
        notes.append(note(b, 1 if red else 2, 0 if down else 1, 0 if red else 1, DOWN if down else UP))
    return v3(notes)


def hard_v3():
    """Hard, v3 schema: diagonal swings, lanes widening every 8 beats, plus bombs, walls, arcs, chains."""
    notes, bombs, walls, arcs, chains = [], [], [], [], []
    for b in range(FIRST_NOTE_BEAT, LAST_BEAT):
        red = b % 2 == 0
        down = (b // 2) % 2 == 0
        # Every other 8-beat block moves to the outer lanes.
        if (b // 8) % 2:
            lane = 0 if red else 3
        else:
            lane = 1 if red else 2
        if down:
            d = DL if red else DR
        else:
            d = UL if red else UR
        if b in (20, 52):
            # Chain: head now, links sweeping down to the bottom row.
            chains.append({"c": 0 if red else 1, "b": b, "x": lane, "y": 2, "d": DOWN,
                           "tb": b + 0.25, "tx": lane, "ty": 0, "sc": 5, "s": 1})
            notes.append(note(b, lane, 2, 0 if red else 1, DOWN))
        else:
            notes.append(note(b, lane, 0 if down else 2, 0 if red else 1, d))
        if b >= CHANGE_BEAT and b % 4 == 2:
            # Off the swing paths: a bottom corner, away from the lanes in use.
            bombs.append({"b": b + 0.5, "x": 0 if (b // 8) % 2 == 0 else 3, "y": 0})
    # Arcs connecting pairs of notes, and walls that sweep in from the sides.
    for b in (12, 44, 60):
        head = next(n for n in notes if n["b"] == b)
        tail = next(n for n in notes if n["b"] == b + 2)
        arcs.append({"c": head["c"], "b": b, "x": head["x"], "y": head["y"], "d": head["d"], "mu": 1,
                     "tb": b + 2, "tx": tail["x"], "ty": tail["y"], "tc": tail["d"], "tmu": 1, "m": 0})
    for b, x in ((24, 0), (36, 3), (64, 0), (68, 3)):
        walls.append({"b": b, "x": x, "y": 0, "d": 2, "w": 1, "h": 5})
    walls.append({"b": 72, "x": 0, "y": 2, "d": 1, "w": 4, "h": 3})  # duck!
    return v3(notes, bombs, walls, arcs, chains)


def info(song_seconds):
    """Info.dat (v2) listing the three difficulties."""
    def diff(name, rank, njs, label):
        """One difficulty entry; njs = note jump speed (m/s)."""
        return {"_difficulty": name, "_difficultyRank": rank, "_beatmapFilename": f"{name}Standard.dat",
                "_noteJumpMovementSpeed": njs, "_noteJumpStartBeatOffset": 0,
                "_customData": {"_difficultyLabel": label}}

    return {
        "_version": "2.1.0",
        "_songName": "FOSSaber Demo",
        "_songSubName": "",
        "_songAuthorName": "FOSSaber",
        "_levelAuthorName": "FOSSaber",
        "_beatsPerMinute": BPM_A,
        "_songTimeOffset": 0,
        "_shuffle": 0,
        "_shufflePeriod": 0.5,
        "_previewStartTime": 4,
        "_previewDuration": min(10, song_seconds),
        "_songFilename": "song.egg",
        "_coverImageFilename": "cover.png",
        "_environmentName": "DefaultEnvironment",
        "_allDirectionsEnvironmentName": "GlassDesertEnvironment",
        "_difficultyBeatmapSets": [{
            "_beatmapCharacteristicName": "Standard",
            "_difficultyBeatmaps": [
                diff("Easy", 1, 10, "v2 · every 2 beats"),
                diff("Normal", 3, 12, "v3 · every beat"),
                diff("Hard", 5, 14, "v3 · bombs, walls, arcs, chains"),
            ],
        }],
    }


def main():
    """Build every file and write the zip (deterministic: fixed dates and ordering)."""
    samples = synth()
    with tempfile.TemporaryDirectory() as tmp:
        egg = os.path.join(tmp, "song.egg")
        write_egg(samples, egg)
        files = {
            "Info.dat": json.dumps(info(len(samples) / RATE), indent=2).encode(),
            "EasyStandard.dat": json.dumps(easy_v2()).encode(),
            "NormalStandard.dat": json.dumps(normal_v3()).encode(),
            "HardStandard.dat": json.dumps(hard_v3()).encode(),
            "cover.png": cover(),
            "song.egg": open(egg, "rb").read(),
        }
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        for name, data in files.items():
            zi = zipfile.ZipInfo(name, ZIP_DATE)
            zi.compress_type = zipfile.ZIP_STORED if name.endswith(".egg") else zipfile.ZIP_DEFLATED
            z.writestr(zi, data)
    with open(OUT, "wb") as f:
        f.write(buf.getvalue())
    print(f"wrote {os.path.relpath(OUT, ROOT)} ({len(buf.getvalue()) // 1024} KiB, {len(samples) / RATE:.1f} s)")


if __name__ == "__main__":
    sys.exit(main())
