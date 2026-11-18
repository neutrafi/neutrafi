/**
 * Mock capture helpers: PCM f32le bytes, base64 and hashes.
 *
 * `docs/protocol/LOCAL_PROTOCOL.md` §8.3 fixes v1 capture at 48 kHz mono f32le.
 * The mock server (and the app's demo capture) use these helpers; a real
 * implementation would record with the platform audio module and stream the
 * same bytes.
 */
import { CAPTURE_SAMPLE_RATE_HZ } from './types';
import { sha256Hex } from './sha256';

const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';

/** Standard RFC 4648 base64 with padding. */
export function encodeBase64(bytes: Uint8Array): string {
  let out = '';
  for (let i = 0; i < bytes.length; i += 3) {
    const a = bytes[i];
    const hasB = i + 1 < bytes.length;
    const hasC = i + 2 < bytes.length;
    const b = hasB ? bytes[i + 1] : 0;
    const c = hasC ? bytes[i + 2] : 0;
    out += B64[a >> 2];
    out += B64[((a & 0x03) << 4) | (b >> 4)];
    out += hasB ? B64[((b & 0x0f) << 2) | (c >> 6)] : '=';
    out += hasC ? B64[c & 0x3f] : '=';
  }
  return out;
}

/** Decode standard base64; used by tests and the mock server's checks. */
export function decodeBase64(value: string): Uint8Array {
  const clean = value.replace(/=+$/, '');
  const out: number[] = [];
  let buffer = 0;
  let bits = 0;
  for (let i = 0; i < clean.length; i += 1) {
    const index = B64.indexOf(clean[i]);
    if (index < 0) throw new Error('invalid base64');
    buffer = (buffer << 6) | index;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out.push((buffer >> bits) & 0xff);
    }
  }
  return Uint8Array.from(out);
}

/** Encode f32 samples as little-endian bytes. */
export function float32ToBytes(samples: Float32Array): Uint8Array {
  const bytes = new Uint8Array(samples.length * 4);
  const view = new DataView(bytes.buffer);
  samples.forEach((sample, index) => view.setFloat32(index * 4, sample, true));
  return bytes;
}

export interface MockPcmChunk {
  base64: string;
  sha256: string;
  sampleCount: number;
  bytes: Uint8Array;
}

/** Build one hashable upload chunk from samples. */
export function pcmChunk(samples: Float32Array): MockPcmChunk {
  const bytes = float32ToBytes(samples);
  return {
    base64: encodeBase64(bytes),
    sha256: sha256Hex(bytes),
    sampleCount: samples.length,
    bytes,
  };
}

/** A quiet 1 kHz tone, useful as deterministic demo audio. */
export function demoPcm(
  sampleRate = CAPTURE_SAMPLE_RATE_HZ,
  durationMs = 100,
  frequencyHz = 1000,
  amplitude = 0.08,
): Float32Array {
  const count = Math.max(1, Math.round((sampleRate * durationMs) / 1000));
  const samples = new Float32Array(count);
  for (let i = 0; i < count; i += 1) {
    samples[i] = amplitude * Math.sin((2 * Math.PI * frequencyHz * i) / sampleRate);
  }
  return samples;
}
