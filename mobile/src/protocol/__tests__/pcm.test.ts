import { decodeBase64, demoPcm, encodeBase64, float32ToBytes, pcmChunk } from '../pcm';
import { sha256Hex } from '../sha256';

describe('SHA-256', () => {
  test('matches the standard test vectors', () => {
    expect(sha256Hex('')).toBe('e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855');
    expect(sha256Hex('abc')).toBe('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
    expect(sha256Hex('The quick brown fox jumps over the lazy dog')).toBe(
      'd7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592',
    );
  });

  test('hashes raw bytes, not the base64 text', () => {
    const bytes = Uint8Array.from([0, 1, 2, 3, 255]);
    expect(sha256Hex(bytes)).toHaveLength(64);
    expect(sha256Hex(encodeBase64(bytes))).not.toBe(sha256Hex(bytes));
  });
});

describe('PCM capture helpers', () => {
  test('base64 round-trips arbitrary bytes', () => {
    const bytes = Uint8Array.from([0, 1, 2, 250, 251, 252, 253, 254, 255]);
    expect(decodeBase64(encodeBase64(bytes))).toEqual(bytes);
    expect(encodeBase64(Uint8Array.from([]))).toBe('');
  });

  test('base64 matches the RFC 4648 example', () => {
    expect(encodeBase64(new TextEncoder().encode('foobar'))).toBe('Zm9vYmFy');
  });

  test('f32 samples are little-endian and hashable', () => {
    const samples = new Float32Array([1, -1]);
    const bytes = float32ToBytes(samples);
    expect(Array.from(bytes)).toEqual([0, 0, 128, 63, 0, 0, 128, 191]);
    const chunk = pcmChunk(samples);
    expect(chunk.sampleCount).toBe(2);
    expect(chunk.sha256).toBe(sha256Hex(bytes));
    expect(decodeBase64(chunk.base64)).toEqual(bytes);
  });

  test('demo PCM is deterministic and at 48 kHz', () => {
    const first = demoPcm(48000, 10);
    const second = demoPcm(48000, 10);
    expect(first.length).toBe(480);
    expect(Array.from(first)).toEqual(Array.from(second));
    expect(Math.max(...Array.from(first))).toBeLessThanOrEqual(0.08);
  });
});
