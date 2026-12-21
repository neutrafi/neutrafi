import type { Platform } from '../platform'
import { resolvePlatform } from '../platform'
import type { OutputsScenario, OutputsState, SoftwareVolumeState } from '../outputsApi'
import type { VolumeChange } from '../volumeApi'
import { OutputsApiError, outputDevice } from './outputsRoutes'
import { seed } from './outputs'

let store: OutputsState | null = null
let storeScenario: OutputsScenario = 'default'
let firstLoadFailed = false

function outputsScenario(search?: string): OutputsScenario {
  const query = search ?? (typeof window === 'undefined' ? '' : window.location.search)
  const value = new URLSearchParams(query).get('outputs')
  switch (value) {
    case 'empty':
    case 'loading':
    case 'error':
    case 'missing':
    case 'group-error':
    case 'survey':
      return value
    default:
      return 'default'
  }
}

export function clone<T>(value: T): T {
  return structuredClone(value)
}

export function resetOutputsMock(
  platform: Platform = resolvePlatform(),
  scenario: OutputsScenario = outputsScenario(),
): void {
  store = seed(platform, scenario)
  storeScenario = scenario
  firstLoadFailed = false
  mockSoftwareLevel = 1
  mockSoftwareMuted = false
}

export function ensureStore(): OutputsState {
  if (!store) resetOutputsMock()
  return store as OutputsState
}

export async function getOutputsState(): Promise<OutputsState> {
  if (!store) resetOutputsMock()
  if (storeScenario === 'loading') return new Promise<OutputsState>(() => {})
  if (storeScenario === 'error' && !firstLoadFailed) {
    firstLoadFailed = true
    throw new OutputsApiError(
      'outputs.scan_failed',
      'Couldn’t enumerate audio devices. The audio server did not answer.',
    )
  }
  return clone(ensureStore())
}

/** Set the device's own master volume. Read-only devices reject honestly. */
export async function setDeviceVolume(id: string, percent: number): Promise<OutputsState> {
  const state = ensureStore()
  const device = outputDevice(state, id)
  if (!device.volumeWritable) {
    throw new OutputsApiError(
      'outputs.volume_unsupported',
      device.volume === 'none'
        ? `${device.name} exposes no volume control.`
        : `${device.name} reports its volume read-only.`,
    )
  }
  device.volumeLevel = Math.max(0, Math.min(100, percent)) / 100
  return clone(state)
}

let mockSoftwareLevel = 1
let mockSoftwareMuted = false

/** The active output's volume as the desktop reports it after a change. */
export function activeVolume(): VolumeChange {
  const state = ensureStore()
  const device = state.devices.find((entry) => entry.id === state.activeOutputId)
  if (device?.volumeWritable) {
    return {
      level: device.volumeLevel ?? 0,
      muted: Boolean(device.muted),
      path: device.transport === 'usb' ? 'usb' : 'hardware',
      deviceName: device.name,
      deviceId: device.id,
    }
  }
  return {
    level: mockSoftwareLevel,
    muted: mockSoftwareMuted,
    path: 'software',
    deviceName: device?.name ?? null,
    deviceId: device?.id ?? null,
  }
}

/** Set the active output's level (0–1), as the master knob does. */
export function setActiveVolume(level: number): VolumeChange {
  if (!Number.isFinite(level) || level < 0 || level > 1) {
    throw new OutputsApiError('volume.invalid', 'Volume must be between 0 and 100 percent.')
  }
  const state = ensureStore()
  const device = state.devices.find((entry) => entry.id === state.activeOutputId)
  if (device?.volumeWritable) device.volumeLevel = level
  else mockSoftwareLevel = level
  return activeVolume()
}

/** Port of volume_control.rs step_level: the next point on the `delta` grid. */
function steppedLevel(level: number, delta: number): number {
  const grid = Math.abs(delta)
  const position = Math.min(Math.max(level, 0), 1) / grid
  const next = delta > 0 ? Math.floor(position + 1e-3) + 1 : Math.ceil(position - 1e-3) - 1
  return Math.min(Math.max(next * grid, 0), 1)
}

/** A volume key step: moves the active output and unmutes it. `delta` is validated by the caller. */
export function stepActiveVolume(delta: number): VolumeChange {
  const state = ensureStore()
  const device = state.devices.find((entry) => entry.id === state.activeOutputId)
  if (device?.muteWritable) device.muted = false
  else mockSoftwareMuted = false
  if (device?.volumeWritable) device.volumeLevel = steppedLevel(device.volumeLevel ?? 0, delta)
  else mockSoftwareLevel = steppedLevel(mockSoftwareLevel, delta)
  return activeVolume()
}

/** Mute toggle on the active output; software mute when it has no mute control. */
export function toggleActiveMute(): VolumeChange {
  const state = ensureStore()
  const device = state.devices.find((entry) => entry.id === state.activeOutputId)
  if (device?.muteWritable) device.muted = !device.muted
  else mockSoftwareMuted = !mockSoftwareMuted
  return activeVolume()
}

export async function getSoftwareVolume(): Promise<SoftwareVolumeState> {
  return { level: mockSoftwareLevel, active: false }
}

export async function setSoftwareVolume(level: number): Promise<SoftwareVolumeState> {
  if (!Number.isFinite(level) || level < 0 || level > 1) {
    throw new OutputsApiError('software_volume.invalid', 'Software volume must be between 0 and 1.')
  }
  mockSoftwareLevel = level
  return { level, active: false }
}

/** Mute or unmute the device itself. */
export async function setDeviceMute(id: string, muted: boolean): Promise<OutputsState> {
  const state = ensureStore()
  const device = outputDevice(state, id)
  if (!device.muteWritable) {
    throw new OutputsApiError('outputs.mute_unsupported', `${device.name} reports mute read-only.`)
  }
  device.muted = muted
  return clone(state)
}
