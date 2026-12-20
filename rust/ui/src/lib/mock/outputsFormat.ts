import { formatReadOnlyNote, type Platform } from '../platform'
import type { AudioDevice, OutputFormat } from '../outputsApi'
import { OutputsApiError } from './outputsRoutes'
import { ensureStore } from './outputsState'

/**
 * Browser mock of the buffer and bit-depth commands. macOS and Linux write
 * (Linux with a range-free buffer); Windows reports them read-only. A saved
 * value of zero is Linux's Default, which reads back as unset.
 */
const written = new Map<string, { bufferFrames?: number; bitDepth?: number }>()

const RANGE = { min: 16, max: 4096 }
const DEPTHS = [16, 24, 32]

function writes(platform: Platform): boolean {
  return platform === 'mac' || platform === 'linux'
}

function formatFor(platform: Platform, device: AudioDevice): OutputFormat {
  if (!writes(platform)) {
    return {
      channels: device.channels,
      bufferFrames: null,
      bufferFramesRange: null,
      bufferWritable: false,
      bitDepth: null,
      availableBitDepths: [],
      bitDepthWritable: false,
      readOnlyReason: null,
    }
  }
  const saved = written.get(device.id) ?? {}
  if (platform === 'linux') {
    return {
      channels: device.channels,
      bufferFrames: saved.bufferFrames || null,
      bufferFramesRange: null,
      bufferWritable: true,
      bitDepth: saved.bitDepth === 0 ? null : (saved.bitDepth ?? 24),
      availableBitDepths: DEPTHS,
      bitDepthWritable: true,
      readOnlyReason: null,
    }
  }
  return {
    channels: device.channels,
    bufferFrames: saved.bufferFrames ?? 256,
    bufferFramesRange: RANGE,
    bufferWritable: true,
    bitDepth: saved.bitDepth ?? 24,
    availableBitDepths: DEPTHS,
    bitDepthWritable: true,
    readOnlyReason: null,
  }
}

function deviceNamed(deviceId: string): AudioDevice {
  const device = ensureStore().devices.find((entry) => entry.id === deviceId)
  if (!device)
    throw new OutputsApiError('outputs.device_not_found', 'That output is not connected.')
  if (!device.connected) {
    throw new OutputsApiError('outputs.device_missing', 'That output is disconnected.')
  }
  return device
}

export function getOutputFormat(deviceId: string): OutputFormat {
  return formatFor(ensureStore().platform, deviceNamed(deviceId))
}

export function setBufferFrames(deviceId: string, frames: number): OutputFormat {
  const state = ensureStore()
  const device = deviceNamed(deviceId)
  if (!writes(state.platform)) {
    throw new OutputsApiError('devices.unsupported', formatReadOnlyNote(state.platform, 'buffer'))
  }
  if (state.platform === 'mac' && (frames < RANGE.min || frames > RANGE.max)) {
    throw new OutputsApiError(
      'outputs.buffer_invalid',
      `This device takes a buffer from ${RANGE.min} to ${RANGE.max} frames.`,
    )
  }
  written.set(deviceId, { ...written.get(deviceId), bufferFrames: frames })
  return formatFor(state.platform, device)
}

export function setBitDepth(deviceId: string, bits: number): OutputFormat {
  const state = ensureStore()
  const device = deviceNamed(deviceId)
  if (!writes(state.platform)) {
    throw new OutputsApiError('devices.unsupported', formatReadOnlyNote(state.platform, 'bitDepth'))
  }
  const isDefault = state.platform === 'linux' && bits === 0
  if (!isDefault && !DEPTHS.includes(bits)) {
    throw new OutputsApiError(
      'outputs.bit_depth_invalid',
      'This device does not offer that bit depth.',
    )
  }
  written.set(deviceId, { ...written.get(deviceId), bitDepth: bits })
  return formatFor(state.platform, device)
}
