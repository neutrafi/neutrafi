import { buildUploadChunks, float32FromBase64 } from '../capture'
import { websocketUrl } from '../../config'
import { encodeBase64, float32ToBytes } from '../pcm'

describe('real capture helpers', () => {
  test('decodes native little-endian f32 base64', () => {
    const samples = Float32Array.from([0, 0.5, -0.5, 1, -1])
    const base64 = encodeBase64(float32ToBytes(samples))
    expect(Array.from(float32FromBase64(base64))).toEqual(Array.from(samples))
    expect(() => float32FromBase64(encodeBase64(Uint8Array.from([1, 2, 3])))).toThrow(/f32/)
  })

  test('splits samples into contiguous protocol chunks within the byte cap', () => {
    const samples = Float32Array.from([0, 0.1, 0.2, 0.3, 0.4])
    const chunks = buildUploadChunks(samples, 8)
    expect(chunks).toHaveLength(3)
    expect(chunks.map((chunk) => chunk.sampleCount)).toEqual([2, 2, 1])
    expect(chunks.map((chunk) => chunk.sequence)).toEqual([0, 1, 2])
    expect(chunks.map((chunk) => chunk.final)).toEqual([false, false, true])
    expect(chunks.every((chunk) => /^[0-9a-f]{64}$/.test(chunk.sha256))).toBe(true)
  })

  test('builds WSS URLs and brackets IPv6 literals', () => {
    expect(websocketUrl('192.168.1.24')).toBe('wss://192.168.1.24:47931/v1')
    expect(websocketUrl('studio.local', 1234, '/v1')).toBe('wss://studio.local:1234/v1')
    expect(websocketUrl('fe80::1')).toBe('wss://[fe80::1]:47931/v1')
    expect(websocketUrl('[fe80::1]')).toBe('wss://[fe80::1]:47931/v1')
  })
})
