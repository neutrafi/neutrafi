import { isTauri, invokeReal } from './api'
import type { PriorityOutput } from './configTypes'
import {
  groupsNote,
  resolvePlatform,
  sampleRateNote,
  supportsGroups,
  supportsSampleRateChange,
  type Platform,
} from './platform'

export type { PriorityOutput }

/**
 * Browser mock for S-OUT-DEVICES / S-OUT-ROUTES / S-OUT-GROUPS plus the
 * sample-rate and device dialogs.
 *
 * Device enumeration is not wired to a Tauri command yet; this module is the
 * single seam the pages use. Preview knobs:
 * `?outputs=empty|loading|error|missing|group-error|survey`.
 */
export type OutputsScenario =
  'default' | 'empty' | 'loading' | 'error' | 'missing' | 'group-error' | 'survey'
export type Transport =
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
export type DeviceKind = 'output' | 'input'
export type VolumeCapability = 'hardware' | 'software' | 'read-only' | 'none'
export type RouteMode = 'stereo' | 'swap' | 'mono' | 'left' | 'right'
export type FallbackPolicy = 'system' | 'priority' | 'builtin' | 'previous' | 'silence'

export interface DeviceCapabilities {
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
  defaultProfileId: string | null
  /** 0.0–1.0 when the device reports a master level. */
  volumeLevel?: number | null
  volumeWritable?: boolean
  muteWritable?: boolean
  muted?: boolean
  sampleRates?: number[]
  defaultOutput?: boolean
  capabilities?: DeviceCapabilities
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

export interface GroupDestination {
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

export interface ProfileChoice {
  id: string
  name: string
}

export interface OutputsCapabilities {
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
  profiles: ProfileChoice[]
  activeOutputId: string | null
  activeRouteId: string | null
  abPair: string[]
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

export class OutputsApiError extends Error {
  readonly code: string

  constructor(code: string, message: string) {
    super(message)
    this.name = 'OutputsApiError'
    this.code = code
  }
}

export const SAMPLE_RATES = [44_100, 48_000, 88_200, 96_000, 192_000] as const
export const PROFILES: ProfileChoice[] = [
  { id: 'studio', name: 'Studio room' },
  { id: 'flat', name: 'Flat' },
  { id: 'headphones', name: 'Headphones' },
]

interface DeviceSet {
  devices: AudioDevice[]
  activeOutputId: string
  activeRouteId: string
}

function devicesFor(platform: Platform): DeviceSet {
  const builtinName =
    platform === 'win'
      ? 'Speakers (Realtek)'
      : platform === 'linux'
        ? 'Built-in Audio Analog Stereo'
        : 'MacBook Pro Speakers'
  const hdmiName = platform === 'win' ? 'HDMI Output' : 'HDMI Display Audio'
  return {
    activeOutputId: 'out-main',
    activeRouteId: 'route-main',
    devices: [
      {
        id: 'out-main',
        name: 'Main Output',
        kind: 'output',
        transport: 'usb',
        sampleRate: 48_000,
        volume: 'hardware',
        connected: true,
        channels: 8,
        defaultProfileId: 'studio',
        volumeLevel: 0.68,
        volumeWritable: true,
        muteWritable: true,
        muted: false,
        sampleRates: [44_100, 48_000, 88_200, 96_000, 192_000],
        defaultOutput: true,
        capabilities: { volume: true, mute: true, sampleRate: true, defaultOutput: true },
      },
      {
        id: 'out-builtin',
        name: builtinName,
        kind: 'output',
        transport: 'builtin',
        sampleRate: 48_000,
        volume: 'software',
        connected: true,
        channels: 2,
        defaultProfileId: null,
        volumeLevel: 0.5,
        volumeWritable: false,
        muteWritable: false,
        muted: false,
        sampleRates: [44_100, 48_000],
        defaultOutput: false,
        capabilities: { volume: false, mute: false, sampleRate: true, defaultOutput: true },
      },
      {
        id: 'out-hdmi',
        name: hdmiName,
        kind: 'output',
        transport: 'hdmi',
        sampleRate: 48_000,
        volume: 'software',
        connected: true,
        channels: 2,
        defaultProfileId: null,
        volumeLevel: 0.4,
        volumeWritable: false,
        muteWritable: false,
        muted: false,
        sampleRates: [44_100, 48_000],
        defaultOutput: false,
        capabilities: { volume: false, mute: false, sampleRate: true, defaultOutput: true },
      },
      {
        id: 'in-volt',
        name: platform === 'mac' ? 'Volt 2 Input' : 'USB Microphone Input',
        kind: 'input',
        transport: 'usb',
        sampleRate: 48_000,
        volume: 'software',
        connected: true,
        channels: 2,
        defaultProfileId: null,
        capabilities: { volume: false, mute: false, sampleRate: false, defaultOutput: false },
      },
    ],
  }
}

function seedRoutes(unavailable = false): OutputRoute[] {
  return [
    {
      id: 'route-main',
      name: 'Main Monitors',
      deviceId: 'out-main',
      leftChannel: 1,
      rightChannel: 2,
      mode: 'stereo',
      trimDb: 0,
      balance: 0,
      unavailable,
    },
    {
      id: 'route-near',
      name: 'Nearfields',
      deviceId: 'out-main',
      leftChannel: 3,
      rightChannel: 4,
      mode: 'swap',
      trimDb: -1,
      balance: -10,
      unavailable,
    },
    {
      id: 'route-cue',
      name: 'Cue Mix',
      deviceId: 'out-main',
      leftChannel: 5,
      rightChannel: 6,
      mode: 'stereo',
      trimDb: -3,
      balance: 0,
      unavailable,
    },
  ]
}

function seedGroups(scenario: OutputsScenario): OutputGroup[] {
  return [
    {
      id: 'group-studio',
      name: 'Studio pair',
      sampleRate: 48_000,
      destinations: [
        { routeId: 'route-main', muted: false, trimDb: 0 },
        { routeId: 'route-near', muted: false, trimDb: -1 },
      ],
      playing: true,
      ...(scenario === 'group-error'
        ? { error: { rates: [48_000, 44_100] as [number, number] } }
        : {}),
    },
  ]
}

function seed(platform: Platform, scenario: OutputsScenario): OutputsState {
  const base: OutputsState = {
    platform,
    devices: [],
    routes: [],
    groups: [],
    profiles: PROFILES.map((entry) => ({ ...entry })),
    activeOutputId: null,
    activeRouteId: null,
    abPair: ['route-main', 'route-near'],
    followSystemOutput: true,
    fallback: 'system',
    priority: [],
    returnWhenReappears: false,
    surveyActive: scenario === 'survey',
    capabilities: {
      defaultOutput: true,
      sampleRateChange: platform === 'mac',
      volume: true,
      mute: true,
      groups: platform === 'mac',
      groupPlayback: platform === 'mac',
      notifications: true,
    },
  }

  if (scenario === 'empty') return base

  const set = devicesFor(platform)
  if (scenario === 'missing') {
    const missing = set.devices.map((device) =>
      device.id === 'out-main' ? { ...device, connected: false } : device,
    )
    return {
      ...base,
      devices: missing,
      routes: seedRoutes(true),
      groups: [],
      activeOutputId: 'out-builtin',
      activeRouteId: 'route-main',
      abPair: ['route-main', 'route-near'],
    }
  }

  return {
    ...base,
    devices: set.devices,
    routes: seedRoutes(false),
    groups: seedGroups(scenario),
    activeOutputId: set.activeOutputId,
    activeRouteId: set.activeRouteId,
  }
}

let store: OutputsState | null = null
let storeScenario: OutputsScenario = 'default'
let firstLoadFailed = false

export function outputsScenario(search?: string): OutputsScenario {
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

function clone<T>(value: T): T {
  return structuredClone(value)
}

export function resetOutputsMock(
  platform: Platform = resolvePlatform(),
  scenario: OutputsScenario = outputsScenario(),
): void {
  store = seed(platform, scenario)
  storeScenario = scenario
  firstLoadFailed = false
}

function ensureStore(): OutputsState {
  if (!store) resetOutputsMock()
  return store as OutputsState
}

function outputDevice(state: OutputsState, id: string): AudioDevice {
  const device = state.devices.find((entry) => entry.id === id)
  if (!device || device.kind !== 'output') {
    throw new OutputsApiError('outputs.device_not_found', 'That output is not connected.')
  }
  return device
}

function findRoute(state: OutputsState, id: string): OutputRoute {
  const route = state.routes.find((entry) => entry.id === id)
  if (!route) throw new OutputsApiError('outputs.route_not_found', 'That route no longer exists.')
  return route
}

function routeAvailable(state: OutputsState, route: OutputRoute): boolean {
  if (route.unavailable) return false
  const device = state.devices.find((entry) => entry.id === route.deviceId)
  return Boolean(device?.connected)
}

function newId(prefix: string): string {
  return `${prefix}-${Math.random().toString(36).slice(2, 9)}`
}

export async function getOutputsState(): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_state')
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

export async function selectOutput(id: string): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_select_device', { id })
  const state = ensureStore()
  const device = outputDevice(state, id)
  if (!device.connected) {
    throw new OutputsApiError('outputs.device_missing', 'That output is disconnected.')
  }
  state.activeOutputId = id

  let route = state.routes.find((entry) => entry.deviceId === id && !entry.unavailable)
  if (!route) {
    route = {
      id: newId('route'),
      name: 'Main Monitors',
      deviceId: id,
      leftChannel: 1,
      rightChannel: 2,
      mode: 'stereo',
      trimDb: 0,
      balance: 0,
    }
    state.routes.push(route)
  }
  state.activeRouteId = route.id
  return clone(state)
}

export async function setDefaultProfile(
  deviceId: string,
  profileId: string | null,
): Promise<OutputsState> {
  if (isTauri) {
    return invokeReal<OutputsState>('outputs_set_default_profile', { deviceId, profileId })
  }
  const state = ensureStore()
  const device = outputDevice(state, deviceId)
  if (profileId && !state.profiles.some((entry) => entry.id === profileId)) {
    throw new OutputsApiError('outputs.profile_not_found', 'That profile no longer exists.')
  }
  device.defaultProfileId = profileId
  return clone(state)
}

export async function setFollowSystemOutput(enabled: boolean): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_set_follow_system', { enabled })
  const state = ensureStore()
  state.followSystemOutput = enabled
  return clone(state)
}

export async function setFallback(policy: FallbackPolicy): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_set_fallback', { policy })
  const state = ensureStore()
  state.fallback = policy
  return clone(state)
}

export async function setPriority(priority: PriorityOutput[]): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_set_priority', { priority })
  const state = ensureStore()
  state.priority = priority.map((entry) => ({ ...entry }))
  return clone(state)
}

export async function setReturnWhenReappears(enabled: boolean): Promise<OutputsState> {
  if (isTauri) {
    return invokeReal<OutputsState>('outputs_set_return_when_reappears', { enabled })
  }
  const state = ensureStore()
  state.returnWhenReappears = enabled
  return clone(state)
}

export async function changeSampleRate(deviceId: string, rate: number): Promise<OutputsState> {
  if (isTauri) {
    return invokeReal<OutputsState>('outputs_change_sample_rate', { deviceId, rate })
  }
  const state = ensureStore()
  if (!supportsSampleRateChange(state.platform)) {
    throw new OutputsApiError('outputs.sample_rate_unsupported', sampleRateNote(state.platform))
  }
  if (state.surveyActive) {
    throw new OutputsApiError('outputs.survey_active', 'Finish or exit the measurement first.')
  }
  if (!SAMPLE_RATES.includes(rate as (typeof SAMPLE_RATES)[number])) {
    throw new OutputsApiError('outputs.sample_rate_invalid', 'That sample rate is not supported.')
  }
  const device = outputDevice(state, deviceId)
  if (!device.connected) {
    throw new OutputsApiError('outputs.device_missing', 'That output is disconnected.')
  }
  device.sampleRate = rate
  return clone(state)
}

export async function setActiveRoute(id: string): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_set_active_route', { id })
  const state = ensureStore()
  const route = findRoute(state, id)
  if (!routeAvailable(state, route)) {
    throw new OutputsApiError(
      'outputs.route_unavailable',
      'Device not connected. Rebind this route first.',
    )
  }
  state.activeRouteId = id
  return clone(state)
}

export async function saveRoute(draft: RouteDraft): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_save_route', { draft })
  const state = ensureStore()
  const name = draft.name.trim()
  if (!name) {
    throw new OutputsApiError('outputs.route_name_required', 'Give the route a name.')
  }
  const device = outputDevice(state, draft.deviceId)
  if (
    !Number.isInteger(draft.leftChannel) ||
    !Number.isInteger(draft.rightChannel) ||
    draft.leftChannel < 1 ||
    draft.rightChannel < 1 ||
    draft.leftChannel > device.channels ||
    draft.rightChannel > device.channels
  ) {
    throw new OutputsApiError(
      'outputs.route_channel_invalid',
      'Those channels are not on this device.',
    )
  }
  if (draft.leftChannel === draft.rightChannel) {
    throw new OutputsApiError(
      'outputs.route_channels_equal',
      'Choose different channels for left and right.',
    )
  }
  const trimDb = Math.round(Math.max(-24, Math.min(12, draft.trimDb)) * 10) / 10
  const balance = Math.round(Math.max(-50, Math.min(50, draft.balance)))
  const existing = draft.id ? state.routes.find((entry) => entry.id === draft.id) : undefined
  if (existing) {
    Object.assign(existing, {
      name,
      deviceId: draft.deviceId,
      leftChannel: draft.leftChannel,
      rightChannel: draft.rightChannel,
      mode: draft.mode,
      trimDb,
      balance,
      unavailable: false,
    })
    return clone(state)
  }
  const route: OutputRoute = {
    id: newId('route'),
    name,
    deviceId: draft.deviceId,
    leftChannel: draft.leftChannel,
    rightChannel: draft.rightChannel,
    mode: draft.mode,
    trimDb,
    balance,
  }
  state.routes.push(route)
  if (!state.activeRouteId) state.activeRouteId = route.id
  return clone(state)
}

export async function deleteRoute(id: string): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_delete_route', { id })
  const state = ensureStore()
  if (state.routes.length <= 1) {
    throw new OutputsApiError('outputs.last_route', 'The last route cannot be deleted.')
  }
  findRoute(state, id)
  state.routes = state.routes.filter((entry) => entry.id !== id)
  state.abPair = state.abPair.filter((entry) => entry !== id)
  if (state.activeRouteId === id) {
    state.activeRouteId = state.routes.find((entry) => routeAvailable(state, entry))?.id ?? null
  }
  for (const group of state.groups) {
    group.destinations = group.destinations.filter((entry) => entry.routeId !== id)
  }
  state.groups = state.groups.filter((group) => group.destinations.length >= 2)
  return clone(state)
}

export async function setAbPair(ids: string[]): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_set_ab_pair', { ids })
  const state = ensureStore()
  const unique = [...new Set(ids)]
  if (unique.length !== 2) {
    throw new OutputsApiError('outputs.ab_pair_size', 'Select exactly two routes.')
  }
  for (const id of unique) findRoute(state, id)
  state.abPair = unique
  return clone(state)
}

export async function switchAb(): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_switch_ab')
  const state = ensureStore()
  if (state.abPair.length !== 2) {
    throw new OutputsApiError('outputs.ab_pair_size', 'Select exactly two routes.')
  }
  const [a, b] = state.abPair
  const targetId = state.activeRouteId === a ? b : a
  const target = findRoute(state, targetId)
  if (!routeAvailable(state, target)) {
    const label = targetId === a ? 'A' : 'B'
    throw new OutputsApiError(
      'outputs.ab_unavailable',
      `${label} is disconnected, staying on the other route.`,
    )
  }
  state.activeRouteId = targetId
  return clone(state)
}

export async function setGroupDestinationMuted(
  groupId: string,
  routeId: string,
  muted: boolean,
): Promise<OutputsState> {
  if (isTauri) {
    return invokeReal<OutputsState>('outputs_set_group_destination_muted', {
      groupId,
      routeId,
      muted,
    })
  }
  const state = ensureStore()
  const group = state.groups.find((entry) => entry.id === groupId)
  if (!group) throw new OutputsApiError('outputs.group_not_found', 'That group no longer exists.')
  const destination = group.destinations.find((entry) => entry.routeId === routeId)
  if (!destination) {
    throw new OutputsApiError('outputs.destination_not_found', 'That destination was removed.')
  }
  destination.muted = muted
  return clone(state)
}

export async function setGroupDestinationTrim(
  groupId: string,
  routeId: string,
  trimDb: number,
): Promise<OutputsState> {
  if (isTauri) {
    return invokeReal<OutputsState>('outputs_set_group_destination_trim', {
      groupId,
      routeId,
      trimDb,
    })
  }
  const state = ensureStore()
  const group = state.groups.find((entry) => entry.id === groupId)
  if (!group) throw new OutputsApiError('outputs.group_not_found', 'That group no longer exists.')
  const destination = group.destinations.find((entry) => entry.routeId === routeId)
  if (!destination) {
    throw new OutputsApiError('outputs.destination_not_found', 'That destination was removed.')
  }
  // Group trims only attenuate, like the host.
  destination.trimDb = Math.round(Math.max(-24, Math.min(0, trimDb)) * 10) / 10
  return clone(state)
}

export async function setGroupPlaying(groupId: string, playing: boolean): Promise<OutputsState> {
  if (isTauri) {
    return invokeReal<OutputsState>('outputs_set_group_playing', { groupId, playing })
  }
  const state = ensureStore()
  const group = state.groups.find((entry) => entry.id === groupId)
  if (!group) throw new OutputsApiError('outputs.group_not_found', 'That group no longer exists.')
  if (group.error) {
    throw new OutputsApiError(
      'outputs.group_clock_mismatch',
      'Devices disagree on sample rate. Resolve the clock first.',
    )
  }
  group.playing = playing
  return clone(state)
}

export async function createGroup(name: string, routeIds: string[]): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_create_group', { name, routeIds })
  const state = ensureStore()
  if (!supportsGroups(state.platform)) {
    throw new OutputsApiError(
      'outputs.groups_unsupported',
      groupsNote(state.platform) ?? 'Groups are not supported on this platform.',
    )
  }
  const trimmed = name.trim()
  if (!trimmed) throw new OutputsApiError('outputs.group_name_required', 'Give the group a name.')
  const unique = [...new Set(routeIds)]
  if (unique.length < 2) {
    throw new OutputsApiError('outputs.group_destinations', 'Pick at least two routes.')
  }
  const routes = unique.map((id) => findRoute(state, id))
  const rates = routes.map((route) => outputDevice(state, route.deviceId).sampleRate)
  if (new Set(rates).size > 1) {
    throw new OutputsApiError(
      'outputs.group_clock_mismatch',
      `Devices disagree on sample rate: ${rates[0] / 1000} kHz and ${rates[1] / 1000} kHz.`,
    )
  }
  state.groups.push({
    id: newId('group'),
    name: trimmed,
    sampleRate: rates[0],
    destinations: routes.map((route) => ({ routeId: route.id, muted: false, trimDb: 0 })),
    playing: false,
  })
  return clone(state)
}

export async function deleteGroup(id: string): Promise<OutputsState> {
  if (isTauri) return invokeReal<OutputsState>('outputs_delete_group', { id })
  const state = ensureStore()
  const group = state.groups.find((entry) => entry.id === id)
  if (!group) throw new OutputsApiError('outputs.group_not_found', 'That group no longer exists.')
  state.groups = state.groups.filter((entry) => entry.id !== id)
  const fallback = state.routes.find((entry) => routeAvailable(state, entry))
  if (fallback) state.activeRouteId = fallback.id
  return clone(state)
}

/** Set the device's own master volume. Read-only devices reject honestly. */
export async function setDeviceVolume(id: string, percent: number): Promise<OutputsState> {
  if (isTauri) {
    return invokeReal<OutputsState>('outputs_set_device_volume', { deviceId: id, percent })
  }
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

/**
 * Software volume for outputs with no hardware level. `level` is 0.0–1.0 (the
 * taper is applied in the audio path). `active` is true while Neutrafi processes
 * system audio, the only time the level reaches the output.
 */
export interface SoftwareVolumeState {
  level: number
  active: boolean
}

let mockSoftwareLevel = 1

export async function getSoftwareVolume(): Promise<SoftwareVolumeState> {
  if (isTauri) return invokeReal<SoftwareVolumeState>('software_volume_get')
  return { level: mockSoftwareLevel, active: false }
}

export async function setSoftwareVolume(level: number): Promise<SoftwareVolumeState> {
  if (isTauri) return invokeReal<SoftwareVolumeState>('software_volume_set', { level })
  if (!Number.isFinite(level) || level < 0 || level > 1) {
    throw new OutputsApiError('software_volume.invalid', 'Software volume must be between 0 and 1.')
  }
  mockSoftwareLevel = level
  return { level, active: false }
}

/** Mute or unmute the device itself. */
export async function setDeviceMute(id: string, muted: boolean): Promise<OutputsState> {
  if (isTauri) {
    return invokeReal<OutputsState>('outputs_set_device_mute', { deviceId: id, muted })
  }
  const state = ensureStore()
  const device = outputDevice(state, id)
  if (!device.muteWritable) {
    throw new OutputsApiError('outputs.mute_unsupported', `${device.name} reports mute read-only.`)
  }
  device.muted = muted
  return clone(state)
}

/** Ask the host to start its CoreAudio device listener (no-op in a browser). */
export async function startDeviceWatch(): Promise<void> {
  if (!isTauri) return
  try {
    await invokeReal<void>('devices_watch_start')
  } catch {
    // A missing listener must not stop the page from loading devices.
  }
}

/** Refresh trigger for device add/remove/default changes. */
export async function subscribeDeviceChanges(onChange: () => void): Promise<() => void> {
  if (!isTauri) return () => {}
  try {
    const { listen } = await import('@tauri-apps/api/event')
    return await listen('device://changed', () => onChange())
  } catch {
    return () => {}
  }
}

/** Plain-text notices from automatic output fallback and return. */
export async function subscribeOutputNotices(
  onNotice: (message: string) => void,
): Promise<() => void> {
  if (!isTauri) return () => {}
  try {
    const { listen } = await import('@tauri-apps/api/event')
    return await listen<string>('output://notice', (event) => onNotice(event.payload))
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

export function abTag(routeId: string, pair: string[]): 'A' | 'B' | null {
  if (pair[0] === routeId) return 'A'
  if (pair[1] === routeId) return 'B'
  return null
}
