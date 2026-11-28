import json
import math
import struct
import subprocess
import sys
import tempfile
import unittest
import wave
from pathlib import Path

SCRIPT = Path(__file__).parent / "audio-verification.py"


def run_tool(*args):
    return subprocess.run([sys.executable, str(SCRIPT), *map(str, args)], text=True,
                          capture_output=True)


class AudioVerificationTests(unittest.TestCase):
    def test_generate_manifest_and_no_overwrite(self):
        with tempfile.TemporaryDirectory() as td:
            path = Path(td) / "fixture.wav"
            first = run_tool("generate", "--output", path, "--seconds", "0.25")
            self.assertEqual(first.returncode, 0, first.stderr)
            manifest = json.loads(first.stdout)
            self.assertEqual(manifest["sample_rate"], 44100)
            self.assertEqual(manifest["frequencies_hz"], [440, 880])
            second = run_tool("generate", "--output", path, "--seconds", "0.25")
            self.assertNotEqual(second.returncode, 0)
            self.assertIn("already exists", second.stderr)
            measured = run_tool("analyze", path)
            self.assertEqual(measured.returncode, 0, measured.stderr)
            data = json.loads(measured.stdout)
            self.assertEqual(data["frames"], 11025)
            self.assertLess(data["channels"][0]["component_dbfs"]["440"], -36 + 1)
            self.assertGreater(data["channels"][0]["component_dbfs"]["440"], -50)
            self.assertGreater(data["channels"][1]["component_dbfs"]["880"], -50)

    def test_float32_and_timeseries(self):
        with tempfile.TemporaryDirectory() as td:
            path = Path(td) / "float.wav"
            rate, frames = 8000, 16000
            payload = b"".join(struct.pack("<ff", 0.25 * math.sin(2 * math.pi * 440 * i / rate),
                                             0.1 * math.sin(2 * math.pi * 880 * i / rate)) for i in range(frames))
            with wave.open(str(path), "wb") as out:
                out.setnchannels(2); out.setsampwidth(4); out.setframerate(rate); out.setcomptype("NONE", "not compressed")
                # wave writes format 3 only on Python versions that support it; patch fmt tag below.
                out.writeframes(payload)
            raw = bytearray(path.read_bytes()); raw[20:22] = struct.pack("<H", 3); path.write_bytes(raw)
            result = run_tool("analyze", path, "--timeseries")
            self.assertEqual(result.returncode, 0, result.stderr)
            data = json.loads(result.stdout)
            self.assertEqual(data["encoding"], "IEEE_FLOAT32")
            self.assertEqual(len(data["time_series"]), 2)
            self.assertGreater(data["channels"][0]["peak_dbfs"], -13)

    def test_rejects_malformed_alignment_nonfinite_and_unsupported(self):
        with tempfile.TemporaryDirectory() as td:
            malformed = Path(td) / "bad.wav"
            malformed.write_bytes(b"RIFF\x00\x00\x00\x00WAVEfmt ")
            self.assertNotEqual(run_tool("analyze", malformed).returncode, 0)
            nonfinite = Path(td) / "nan.wav"
            payload = struct.pack("<ff", float("nan"), 0.0)
            with wave.open(str(nonfinite), "wb") as out:
                out.setnchannels(2); out.setsampwidth(4); out.setframerate(8000); out.writeframes(payload)
            raw = bytearray(nonfinite.read_bytes()); raw[20:22] = struct.pack("<H", 3); nonfinite.write_bytes(raw)
            result = run_tool("analyze", nonfinite)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("non-finite", result.stderr)
            unsupported = Path(td) / "mono.wav"
            with wave.open(str(unsupported), "wb") as out:
                out.setnchannels(1); out.setsampwidth(2); out.setframerate(44100); out.writeframes(b"\0\0")
            self.assertNotEqual(run_tool("analyze", unsupported).returncode, 0)

    def test_extensible_pcm_and_clipping_counts(self):
        with tempfile.TemporaryDirectory() as td:
            path = Path(td) / "extensible.wav"
            # WAVE_FORMAT_EXTENSIBLE, stereo PCM16, PCM subtype GUID (Data1=1).
            fmt = struct.pack("<HHIIHHHHI16s", 0xFFFE, 2, 8000, 32000, 4, 16,
                              22, 16, 3, b"\x01\x00\x00\x00\x00\x00\x10\x00\x80\x00\x00\xaa\x00\x38\x9b\x71")
            payload = struct.pack("<hhhh", 32767, -32768, 0, 0)
            raw = b"RIFF" + struct.pack("<I", 4 + (8 + len(fmt)) + (8 + len(payload))) + b"WAVE"
            raw += b"fmt " + struct.pack("<I", len(fmt)) + fmt + b"data" + struct.pack("<I", len(payload)) + payload
            path.write_bytes(raw)
            result = run_tool("analyze", path)
            self.assertEqual(result.returncode, 0, result.stderr)
            data = json.loads(result.stdout)
            self.assertEqual(data["encoding"], "PCM")
            self.assertEqual(data["channels"][0]["clipped_samples"], 1)
            self.assertEqual(data["channels"][1]["clipped_samples"], 1)

    def test_silence_is_finite_and_reports_silent_channels(self):
        with tempfile.TemporaryDirectory() as td:
            path = Path(td) / "silence.wav"
            with wave.open(str(path), "wb") as out:
                out.setnchannels(2); out.setsampwidth(2); out.setframerate(8000)
                out.writeframes(b"\0\0\x10\x00" * 8000)
            result = run_tool("analyze", path, "--timeseries")
            self.assertEqual(result.returncode, 0, result.stderr)
            data = json.loads(result.stdout)
            self.assertTrue(data["channels"][0]["silent"])
            self.assertEqual(data["channels"][0]["peak_dbfs"], -200.0)
            self.assertFalse(data["channels"][1]["silent"])
            self.assertTrue(data["time_series"][0]["channels"][0]["silent"])

    def test_rejects_bad_extensible_guid_boundary_and_tiny_generation(self):
        with tempfile.TemporaryDirectory() as td:
            path = Path(td) / "bad-ext.wav"
            fmt = struct.pack("<HHIIHHHHI16s", 0xFFFE, 2, 8000, 32000, 4, 16,
                              22, 16, 3, b"\x02\x00\x00\x00\x00\x00\x10\x00\x80\x00\x00\xaa\x00\x38\x9b\x71")
            payload = b"\0\0\0\0"
            raw = b"RIFF" + struct.pack("<I", 4 + 8 + len(fmt) + 8 + len(payload) + 1) + b"WAVE"
            raw += b"fmt " + struct.pack("<I", len(fmt)) + fmt + b"data" + struct.pack("<I", len(payload)) + payload
            path.write_bytes(raw)
            result = run_tool("analyze", path)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("RIFF size", result.stderr)
            tiny = run_tool("generate", "--output", Path(td) / "tiny.wav", "--sample-rate", "8000", "--seconds", "0.00001")
            self.assertNotEqual(tiny.returncode, 0)
            self.assertIn("too short", tiny.stderr)
            for seconds in ("nan", "inf", "-inf"):
                invalid = run_tool("generate", "--output", Path(td) / (seconds + ".wav"), "--seconds", seconds)
                self.assertNotEqual(invalid.returncode, 0)


if __name__ == "__main__":
    unittest.main()
