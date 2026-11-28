#!/usr/bin/env python3
"""Bounded, offline WAV source and measurement helper.

This intentionally does not open audio devices.  It generates deterministic
stereo fixtures and measures files supplied by the caller.
"""
import argparse
import json
import math
import os
import struct
import sys

MAX_BYTES = 100 * 1024 * 1024
MAX_SECONDS = 300.0
MIN_RATE, MAX_RATE = 8000, 192000
FULL_SCALE = {16: 32768.0, 24: 8388608.0, 32: 2147483648.0}


class AudioVerificationError(ValueError):
    pass


def _db(value):
    # Keep machine-readable output finite.  A separate ``silent`` field makes
    # the floor distinguishable from a genuinely measured -200 dBFS signal.
    return -200.0 if value <= 0 else 20.0 * math.log10(value)


def _bounded(args):
    if not (MIN_RATE <= args.sample_rate <= MAX_RATE):
        raise AudioVerificationError("sample rate must be between 8000 and 192000 Hz")
    if not (math.isfinite(args.seconds) and 0 < args.seconds <= MAX_SECONDS):
        raise AudioVerificationError("seconds must be greater than 0 and no more than 300")


def generate(args):
    _bounded(args)
    frames = int(round(args.sample_rate * args.seconds))
    if frames < 1:
        raise AudioVerificationError("requested duration is too short to produce one frame")
    expected = 44 + frames * 2 * 2
    if expected > MAX_BYTES:
        raise AudioVerificationError("requested output exceeds 100 MiB limit")
    amplitude = 10.0 ** (-36.0 / 20.0)
    ramp = max(1, min(frames // 20, int(args.sample_rate * 0.02)))
    payload = bytearray()
    for i in range(frames):
        envelope = min(1.0, (i + 1) / ramp, (frames - i) / ramp)
        left = int(round(amplitude * envelope * 32767.0 * math.sin(2 * math.pi * 440 * i / args.sample_rate)))
        right = int(round(amplitude * envelope * 32767.0 * math.sin(2 * math.pi * 880 * i / args.sample_rate)))
        payload += struct.pack("<hh", left, right)
    path = os.fspath(args.output)
    try:
        with open(path, "xb") as out:
            out.write(b"RIFF")
            out.write(struct.pack("<I4s4sIHHIIHH4sI", 36 + len(payload), b"WAVE", b"fmt ", 16,
                                  1, 2, args.sample_rate, args.sample_rate * 4, 4, 16, b"data", len(payload)))
            out.write(payload)
    except FileExistsError:
        raise AudioVerificationError("output already exists (refusing to overwrite)")
    manifest = {"path": os.path.abspath(path), "sample_rate": args.sample_rate,
                "seconds": frames / args.sample_rate, "frames": frames, "channels": 2,
                "encoding": "PCM16", "frequencies_hz": [440, 880], "target_peak_dbfs": -36.0}
    print(json.dumps(manifest, sort_keys=True))


def _chunks(data):
    if len(data) < 12 or data[:4] != b"RIFF" or data[8:12] != b"WAVE":
        raise AudioVerificationError("not a RIFF/WAVE file")
    declared = struct.unpack_from("<I", data, 4)[0]
    boundary = declared + 8
    if boundary != len(data):
        raise AudioVerificationError("RIFF size does not match file boundary")
    pos, fmt, payload = 12, None, None
    while pos < boundary:
        if pos + 8 > boundary:
            raise AudioVerificationError("truncated WAVE chunk header")
        ident, size = data[pos:pos + 4], struct.unpack_from("<I", data, pos + 4)[0]
        start = pos + 8
        end = start + size
        if end > boundary or end + (size & 1) > boundary:
            raise AudioVerificationError("truncated WAVE chunk")
        if ident == b"fmt ":
            if fmt is not None:
                raise AudioVerificationError("duplicate fmt chunk")
            fmt = data[start:end]
        elif ident == b"data":
            if payload is not None:
                raise AudioVerificationError("duplicate data chunk")
            payload = data[start:end]
        pos = end + (size & 1)
    if pos != boundary or fmt is None or payload is None or len(fmt) < 16:
        raise AudioVerificationError("WAVE requires fmt and data chunks")
    return fmt, payload


def _parse(path):
    try:
        size = os.path.getsize(path)
    except OSError as exc:
        raise AudioVerificationError(str(exc))
    if size > MAX_BYTES:
        raise AudioVerificationError("input exceeds 100 MiB limit")
    try:
        with open(path, "rb") as inp:
            fmt, payload = _chunks(inp.read())
    except OSError as exc:
        raise AudioVerificationError(str(exc))
    code, channels, rate, byte_rate, block_align, bits = struct.unpack_from("<HHIIHH", fmt, 0)
    subtype = code
    if code == 0xFFFE:
        cb_size = struct.unpack_from("<H", fmt, 16)[0] if len(fmt) >= 18 else 0
        valid_bits = struct.unpack_from("<H", fmt, 18)[0] if len(fmt) >= 20 else 0
        guid = fmt[24:40] if len(fmt) >= 40 else b""
        pcm_guid = b"\x01\x00\x00\x00\x00\x00\x10\x00\x80\x00\x00\xaa\x00\x38\x9b\x71"
        float_guid = b"\x03\x00\x00\x00\x00\x00\x10\x00\x80\x00\x00\xaa\x00\x38\x9b\x71"
        if len(fmt) < 40 or cb_size < 22 or valid_bits == 0 or guid not in (pcm_guid, float_guid):
            raise AudioVerificationError("invalid WAVE_FORMAT_EXTENSIBLE fmt chunk")
        if valid_bits != bits:
            raise AudioVerificationError("unsupported extensible valid-bit depth")
        subtype = 1 if guid == pcm_guid else 3
    if channels != 2:
        raise AudioVerificationError("only stereo WAV files are supported")
    if not (MIN_RATE <= rate <= MAX_RATE) or bits not in (16, 24, 32):
        raise AudioVerificationError("unsupported sample rate or bit depth")
    if subtype not in (1, 3) or (subtype == 3 and bits != 32):
        raise AudioVerificationError("unsupported WAV encoding (PCM16/24/32 or float32 required)")
    expected_align = channels * (bits // 8)
    if block_align != expected_align or byte_rate != rate * block_align or len(payload) % block_align:
        raise AudioVerificationError("invalid frame alignment or byte rate")
    frames = len(payload) // block_align
    duration = frames / rate
    if not (0 < duration <= MAX_SECONDS):
        raise AudioVerificationError("duration must be greater than 0 and no more than 300 seconds")
    samples = [[], []]
    clipped = [0, 0]
    for i in range(frames):
        off = i * block_align
        for ch in range(2):
            raw = payload[off + ch * bits // 8:off + (ch + 1) * bits // 8]
            if subtype == 3:
                value = struct.unpack("<f", raw)[0]
                scale = 1.0
                is_rail = abs(value) >= scale
            elif bits == 16:
                integer = struct.unpack("<h", raw)[0]; value = integer / FULL_SCALE[16]; scale = 1.0
                is_rail = integer in (-32768, 32767)
            elif bits == 24:
                integer = int.from_bytes(raw, "little", signed=True); value = integer / FULL_SCALE[24]; scale = 1.0
                is_rail = integer in (-8388608, 8388607)
            else:
                integer = struct.unpack("<i", raw)[0]; value = integer / FULL_SCALE[32]; scale = 1.0
                is_rail = integer in (-2147483648, 2147483647)
            if not math.isfinite(value):
                raise AudioVerificationError("non-finite sample encountered")
            samples[ch].append(value)
            if is_rail:
                clipped[ch] += 1
    return {"sample_rate": rate, "bits": bits, "encoding": "IEEE_FLOAT32" if subtype == 3 else "PCM",
            "frames": frames, "duration_seconds": duration, "samples": samples, "clipped": clipped}


def _component(samples, rate, frequency):
    n = len(samples)
    if not n: return float("-inf")
    c = sum(v * math.cos(2 * math.pi * frequency * i / rate) for i, v in enumerate(samples))
    s = sum(v * math.sin(2 * math.pi * frequency * i / rate) for i, v in enumerate(samples))
    return _db(2.0 * math.hypot(c, s) / n)


def _metrics(samples, rate):
    peak = max(abs(v) for v in samples)
    return {"peak_dbfs": _db(peak), "silent": peak == 0.0,
            "rms_dbfs": _db(math.sqrt(sum(v * v for v in samples) / len(samples))),
            "component_dbfs": {"440": _component(samples, rate, 440), "880": _component(samples, rate, 880)}}


def analyze(args):
    parsed = _parse(args.input)
    result = {k: parsed[k] for k in ("sample_rate", "bits", "encoding", "frames", "duration_seconds")}
    result["channels"] = [{"channel": i + 1, **_metrics(parsed["samples"][i], parsed["sample_rate"]),
                           "clipped_samples": parsed["clipped"][i]} for i in range(2)]
    if args.timeseries:
        result["time_series"] = []
        step = parsed["sample_rate"]
        for start in range(0, parsed["frames"], step):
            end = min(start + step, parsed["frames"])
            result["time_series"].append({"start_seconds": start / step, "end_seconds": end / step,
                "channels": [_metrics(parsed["samples"][c][start:end], step) for c in range(2)]})
    print(json.dumps(result, allow_nan=False, sort_keys=True))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    gen = sub.add_parser("generate"); gen.add_argument("--output", type=str, required=True); gen.add_argument("--sample-rate", type=int, default=44100); gen.add_argument("--seconds", type=float, default=12.0); gen.set_defaults(func=generate)
    ana = sub.add_parser("analyze"); ana.add_argument("input", type=str); ana.add_argument("--timeseries", "--time-series", action="store_true"); ana.set_defaults(func=analyze)
    try:
        args = parser.parse_args(argv); args.func(args)
        return 0
    except (AudioVerificationError, OSError, struct.error) as exc:
        print("audio-verification: " + str(exc), file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
