import { updateOnboarding } from '@/onboarding/onboardingStore'
import { call, subscribe } from './api'
import type { PriorityOutput } from './configTypes'
import type { Platform } from './platform'

export type { PriorityOutput }
export const SAMPLE_RATES = [44_100, 48_000, 88_200, 96_000, 192_000] as const

/**
 * Preview knobs for the browser mock (`mock/outputsState.ts`):
 * `?outputs=empty|loading|error|missing|group-error|survey`.
 */
export type OutputsScenario =
  'default' | 'empty' | 'loading' | 'error' | 'missing' | 'group-error' | 'survey'
type Transport =
  | 'usb'
  | 'builtin'
  | 'hdmi'
  | 'virtual'
  | 'bluetooth'
  | 'aggregate'
  | 'displayPort'
  | 'airPlay'
  | 'thunderbolt'
  | 'firewire'
  | 'pci'
  | 'unknown'
type DeviceKind = 'output' | 'input'
type VolumeCapability = 'hardware' | 'system' | 'software' | 'read-only' | 'none'
export type RouteMode = 'stereo' | 'swap' | 'mono' | 'left' | 'right'
export type FallbackPolicy = 'system' | 'priority' | 'builtin' | 'previous' | 'silence'

interface DeviceCapabilities {
  volume: boolean
  mute: boolean
  sampleRate: boolean
  defaultOutput: boolean
}

export interface AudioDevice {
  id: string
  name: string
  kind: DeviceKind
  transport: Transport
  sampleRate: number
  volume: VolumeCapability
  connected: boolean
  channels: number
  /** 0.0–1.0 when the device reports a master level. */
  volumeLevel?: number | null
  volumeWritable?: boolean
  muteWritable?: boolean
  muted?: boolean
  sampleRates?: number[]
  /** Why the sample rate cannot be changed here. Null or absent when it can. */
  sampleRateReason?: string | null
  defaultOutput?: boolean
  capabilities?: DeviceCapabilities
}

const TRANSPORTS: Record<Transport, string | null> = {
  usb: 'USB',
  builtin: 'Built-in',
  hdmi: 'HDMI',
  virtual: 'Virtual',
  bluetooth: 'Bluetooth',
  aggregate: 'Aggregate',
  displayPort: 'DisplayPort',
  airPlay: 'AirPlay',
  thunderbolt: 'Thunderbolt',
  firewire: 'FireWire',
  pci: 'PCI',
  unknown: null,
}

/** Names by lower-case id: the measurement devices say "builtIn", the outputs "builtin". */
const CONNECTION_NAMES = new Map(
  Object.entries(TRANSPORTS).map(([id, name]) => [id.toLowerCase(), name]),
)

/** "USB · " to start a device's detail line, or nothing when the system does not name the connection. */
export function connectionPrefix(device: { transport: string }): string {
  const name = CONNECTION_NAMES.get(device.transport.toLowerCase())
  return name ? `${name} · ` : ''
}

export interface OutputRoute {
  id: string
  name: string
  deviceId: string
  leftChannel: number
  rightChannel: number
  mode: RouteMode
  trimDb: number
  balance: number
  unavailable?: boolean
}

interface GroupDestination {
  routeId: string
  muted: boolean
  trimDb: number
}

export interface OutputGroup {
  id: string
  name: string
  sampleRate: number
  destinations: GroupDestination[]
  playing: boolean
  error?: { rates: [number, number] }
  /** Why playback stopped on its own, or which destinations it left out. */
  notice?: string
}

interface OutputsCapabilities {
  defaultOutput: boolean
  sampleRateChange: boolean
  volume: boolean
  mute: boolean
  groups: boolean
  groupPlayback: boolean
  notifications: boolean
}

export interface OutputsState {
  platform: Platform
  devices: AudioDevice[]
  routes: OutputRoute[]
  groups: OutputGroup[]
  activeOutputId: string | null
  activeRouteId: string | null
  comparePair: string[]
  followSystemOutput: boolean
  fallback: FallbackPolicy
  priority: PriorityOutput[]
  returnWhenReappears: boolean
  surveyActive: boolean
  capabilities?: OutputsCapabilities
}

export interface RouteDraft {
  id?: string
  name: string
  deviceId: string
  leftChannel: number
  rightChannel: number
  mode: RouteMode
  trimDb: number
  balance: number
}

export async function getOutputsState(): Promise<OutputsState> {
  return call<OutputsState>('outputs_state')
}

export async function selectOutput(id: string): Promise<OutputsState> {
  const state = await call<OutputsState>('outputs_select_device', { id })
  // Any choice completes "Choose your output" on Home, not only the wizard's.
  updateOnboarding({ outputConfirmed: true })
  return state
}

export async function setFollowSystemOutput(enabled: boolean): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_follow_system', { enabled })
}

export async function setFallback(policy: FallbackPolicy): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_fallback', { policy })
}

export async function setPriority(priority: PriorityOutput[]): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_priority', { priority })
}

export async function setReturnWhenReappears(enabled: boolean): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_return_when_reappears', { enabled })
}

/** Step aside while Neutrafi is off (macOS and Linux). Saved to config.toml. */
export async function setBitPerfectWhenOff(enabled: boolean): Promise<void> {
  await call<void>('outputs_set_bit_perfect_when_off', { enabled })
}

export async function changeSampleRate(deviceId: string, rate: number): Promise<OutputsState> {
  return call<OutputsState>('outputs_change_sample_rate', { deviceId, rate })
}

/**
 * On Linux, a rate, buffer or bit depth of zero means "the system's choice":
 * Neutrafi removes its own setting for that value.
 */
export const SYSTEM_DEFAULT = 0

/** Buffer size and bit depth of one output. Null fields are not readable here. */
export interface OutputFormat {
  channels: number
  bufferFrames: number | null
  bufferFramesRange: { min: number; max: number } | null
  bufferWritable: boolean
  /** Bits per channel the device receives. */
  bitDepth: number | null
  availableBitDepths: number[]
  bitDepthWritable: boolean
  /** Why the backend refuses writes to this output, or null when it allows them. */
  readOnlyReason: string | null
}

export async function getOutputFormat(deviceId: string): Promise<OutputFormat> {
  return call<OutputFormat>('outputs_device_format', { deviceId })
}

export async function setBufferFrames(deviceId: string, frames: number): Promise<OutputFormat> {
  return call<OutputFormat>('outputs_set_buffer_frames', { deviceId, frames })
}

export async function setBitDepth(deviceId: string, bits: number): Promise<OutputFormat> {
  return call<OutputFormat>('outputs_set_bit_depth', { deviceId, bits })
}

export async function setActiveRoute(id: string): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_active_route', { id })
}

export async function saveRoute(draft: RouteDraft): Promise<OutputsState> {
  return call<OutputsState>('outputs_save_route', { draft })
}

export async function deleteRoute(id: string): Promise<OutputsState> {
  return call<OutputsState>('outputs_delete_route', { id })
}

export async function setComparePair(ids: string[]): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_compare_pair', { ids })
}

export async function switchPair(): Promise<OutputsState> {
  return call<OutputsState>('outputs_switch_pair')
}

export async function setGroupDestinationMuted(
  groupId: string,
  routeId: string,
  muted: boolean,
): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_group_destination_muted', { groupId, routeId, muted })
}

export async function setGroupDestinationTrim(
  groupId: string,
  routeId: string,
  trimDb: number,
): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_group_destination_trim', { groupId, routeId, trimDb })
}

export async function setGroupPlaying(groupId: string, playing: boolean): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_group_playing', { groupId, playing })
}

export async function createGroup(name: string, routeIds: string[]): Promise<OutputsState> {
  return call<OutputsState>('outputs_create_group', { name, routeIds })
}

export async function deleteGroup(id: string): Promise<OutputsState> {
  return call<OutputsState>('outputs_delete_group', { id })
}

/** Set the device's own master volume. Read-only devices reject honestly. */
export async function setDeviceVolume(id: string, percent: number): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_device_volume', { deviceId: id, percent })
}

/** Mute or unmute the device itself. */
export async function setDeviceMute(id: string, muted: boolean): Promise<OutputsState> {
  return call<OutputsState>('outputs_set_device_mute', { deviceId: id, muted })
}

/** Ask the host to start its CoreAudio device listener (no-op in a browser). */
export async function startDeviceWatch(): Promise<void> {
  try {
    await call<void>('devices_watch_start')
  } catch {
    // A missing listener must not stop the page from loading devices.
  }
}

/** Refresh trigger for device add/remove/default changes. */
export async function subscribeDeviceChanges(onChange: () => void): Promise<() => void> {
  try {
    return await subscribe('device://changed', () => onChange())
  } catch {
    return () => {}
  }
}

/** Plain-text notices from automatic output fallback and return. */
export async function subscribeOutputNotices(
  onNotice: (message: string) => void,
): Promise<() => void> {
  try {
    return await subscribe<string>('output://notice', onNotice)
  } catch {
    return () => {}
  }
}

export const ROUTE_MODES: ReadonlyArray<{ value: RouteMode; label: string }> = [
  { value: 'stereo', label: 'Stereo' },
  { value: 'swap', label: 'Swap L/R' },
  { value: 'mono', label: 'Mono' },
  { value: 'left', label: 'Left only' },
  { value: 'right', label: 'Right only' },
]

export function routeModeLabel(mode: RouteMode): string {
  return ROUTE_MODES.find((entry) => entry.value === mode)?.label ?? 'Stereo'
}

export function formatTrimDb(value: number): string {
  const rounded = Math.round(value * 10) / 10
  if (rounded === 0) return '0.0 dB'
  return `${rounded > 0 ? '+' : '−'}${Math.abs(rounded).toFixed(1)} dB`
}

export function formatBalance(value: number): string {
  if (value === 0) return 'C'
  return `${value < 0 ? 'L' : 'R'}${Math.abs(value)}`
}

/** True when the output sounds the same without Neutrafi, as the desktop decides it. */
export function isPlainRoute(route: OutputRoute): boolean {
  return (
    route.leftChannel === 1 &&
    route.rightChannel === 2 &&
    route.mode === 'stereo' &&
    route.trimDb === 0 &&
    route.balance === 0
  )
}

/** The group that plays, in place of any single output or route. */
export function playingGroup(state: OutputsState): OutputGroup | null {
  return state.groups.find((group) => group.playing) ?? null
}

/** The route the sound has on the output in use. A group plays without one. */
export function routeInUse(state: OutputsState): OutputRoute | null {
  if (playingGroup(state)) return null
  return (
    state.routes.find(
      (route) =>
        route.id === state.activeRouteId &&
        route.deviceId === state.activeOutputId &&
        !route.unavailable,
    ) ?? null
  )
}

export function pairTag(routeId: string, pair: string[]): 'A' | 'B' | null {
  if (pair[0] === routeId) return 'A'
  if (pair[1] === routeId) return 'B'
  return null
}
