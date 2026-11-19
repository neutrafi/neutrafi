/**
 * Real microphone capture and protocol chunking.
 *
 * The native module records 48 kHz mono float32 and returns the bytes as
 * base64. `buildUploadChunks` reuses the same f32le/base64/SHA-256 helpers as
 * the mock and keeps every chunk inside `maxChunkBytes` (§8.3, §11.1).
 */
import { TRANSPORT_MODE } from '../config'
import {
  isNativeTransportAvailable,
  recordPcmBase64,
  stopPcmRecording,
} from './native'
import { decodeBase64 } from './pcm'
import { float32ToBytes, pcmChunk } from './pcm'
import { CAPTURE_SAMPLE_RATE_HZ } from './types'

export interface UploadChunk {
  sequence: number
  sampleCount: number
  pcmBase64: string
  sha256: string
  final: boolean
}

export interface CaptureBackend {
  record(durationMs: number): Promise<Float32Array>
  cancel(): void
}

/** Deterministic demo audio for the mock transport (no microphone access). */
export class DemoCaptureBackend implements CaptureBackend {
  async record(durationMs: number): Promise<Float32Array> {
    const safe = Math.max(10, Math.min(durationMs, 200))
    const count = Math.max(1, Math.round((CAPTURE_SAMPLE_RATE_HZ * safe) / 1000))
    const samples = new Float32Array(count)
    for (let index = 0; index < count; index += 1) {
      samples[index] = 0.08 * Math.sin((2 * Math.PI * 1000 * index) / CAPTURE_SAMPLE_RATE_HZ)
    }
    return samples
  }

  cancel(): void {
    // Nothing to stop.
  }
}

/** Native 48 kHz mono float32 capture. */
export class NativeCaptureBackend implements CaptureBackend {
  private cancelled = false

  constructor(private readonly id = `capture-${Date.now().toString(36)}`) {}

  async record(durationMs: number): Promise<Float32Array> {
    this.cancelled = false
    const base64 = await recordPcmBase64(this.id, durationMs)
    const samples = float32FromBase64(base64)
    if (this.cancelled) return new Float32Array(0)
    return samples
  }

  cancel(): void {
    this.cancelled = true
    stopPcmRecording(this.id)
  }
}

/** Decode the native module's little-endian f32 base64 payload. */
export function float32FromBase64(base64: string): Float32Array {
  const bytes = decodeBase64(base64)
  if (bytes.byteLength % 4 !== 0) {
    throw new Error('Microphone capture is not a whole number of f32 samples.')
  }
  const samples = new Float32Array(bytes.byteLength / 4)
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  for (let index = 0; index < samples.length; index += 1) {
    samples[index] = view.getFloat32(index * 4, true)
  }
  return samples
}

/** Split captured samples into contiguous protocol chunks. */
export function buildUploadChunks(
  samples: Float32Array,
  maxChunkBytes = 65_536,
): UploadChunk[] {
  if (samples.length === 0) return []
  const maxSamples = Math.max(1, Math.floor(maxChunkBytes / 4))
  const chunks: UploadChunk[] = []
  for (let offset = 0, sequence = 0; offset < samples.length; offset += maxSamples, sequence += 1) {
    const slice = samples.subarray(offset, Math.min(offset + maxSamples, samples.length))
    const chunk = pcmChunk(slice)
    chunks.push({
      sequence,
      sampleCount: chunk.sampleCount,
      pcmBase64: chunk.base64,
      sha256: chunk.sha256,
      final: offset + maxSamples >= samples.length,
    })
  }
  return chunks
}

/** Return the capture backend selected by the transport mode. */
export function createCaptureBackend(): CaptureBackend {
  if (TRANSPORT_MODE === 'pinned' && isNativeTransportAvailable()) {
    return new NativeCaptureBackend()
  }
  return new DemoCaptureBackend()
}

/** Re-exported for tests that assert exact bytes. */
export { float32ToBytes }
