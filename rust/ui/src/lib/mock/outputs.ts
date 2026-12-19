import {
  groupsNote,
  resolvePlatform,
  sampleRateNote,
  supportsGroups,
  supportsSampleRateChange,
  type Platform,
} from '../platform'
import type {
  AudioDevice,
  OutputGroup,
  OutputRoute,
  OutputsScenario,
  OutputsState,
  PriorityOutput,
  ProfileChoice,
  RouteDraft,
  SoftwareVolumeState,
} from '../outputsApi'
import type { FallbackPolicy } from '../outputsApi'
import type { VolumeChange } from '../volumeApi'

export const SAMPLE_RATES = [44_100, 48_000, 88_200, 96_000, 192_000] as const
const PROFILES: ProfileChoice[] = [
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
  mockSoftwareLevel = 1
  mockSoftwareMuted = false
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

class OutputsApiError extends Error {
  readonly code: string

  constructor(code: string, message: string) {
    super(message)
    this.name = 'OutputsApiError'
    this.code = code
  }
}

async function getOutputsState(): Promise<OutputsState> {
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

async function selectOutput(id: string): Promise<OutputsState> {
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

async function setDefaultProfile(
  deviceId: string,
  profileId: string | null,
): Promise<OutputsState> {
  const state = ensureStore()
  const device = outputDevice(state, deviceId)
  if (profileId && !state.profiles.some((entry) => entry.id === profileId)) {
    throw new OutputsApiError('outputs.profile_not_found', 'That profile no longer exists.')
  }
  device.defaultProfileId = profileId
  return clone(state)
}

async function setFollowSystemOutput(enabled: boolean): Promise<OutputsState> {
  const state = ensureStore()
  state.followSystemOutput = enabled
  return clone(state)
}

async function setFallback(policy: FallbackPolicy): Promise<OutputsState> {
  const state = ensureStore()
  state.fallback = policy
  return clone(state)
}

async function setPriority(priority: PriorityOutput[]): Promise<OutputsState> {
  const state = ensureStore()
  state.priority = priority.map((entry) => ({ ...entry }))
  return clone(state)
}

async function setReturnWhenReappears(enabled: boolean): Promise<OutputsState> {
  const state = ensureStore()
  state.returnWhenReappears = enabled
  return clone(state)
}

async function changeSampleRate(deviceId: string, rate: number): Promise<OutputsState> {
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

async function setActiveRoute(id: string): Promise<OutputsState> {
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

async function saveRoute(draft: RouteDraft): Promise<OutputsState> {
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

async function deleteRoute(id: string): Promise<OutputsState> {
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

async function setAbPair(ids: string[]): Promise<OutputsState> {
  const state = ensureStore()
  const unique = [...new Set(ids)]
  if (unique.length !== 2) {
    throw new OutputsApiError('outputs.ab_pair_size', 'Select exactly two routes.')
  }
  for (const id of unique) findRoute(state, id)
  state.abPair = unique
  return clone(state)
}

async function switchAb(): Promise<OutputsState> {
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

async function setGroupDestinationMuted(
  groupId: string,
  routeId: string,
  muted: boolean,
): Promise<OutputsState> {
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

async function setGroupDestinationTrim(
  groupId: string,
  routeId: string,
  trimDb: number,
): Promise<OutputsState> {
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

async function setGroupPlaying(groupId: string, playing: boolean): Promise<OutputsState> {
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

async function createGroup(name: string, routeIds: string[]): Promise<OutputsState> {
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

async function deleteGroup(id: string): Promise<OutputsState> {
  const state = ensureStore()
  const group = state.groups.find((entry) => entry.id === id)
  if (!group) throw new OutputsApiError('outputs.group_not_found', 'That group no longer exists.')
  state.groups = state.groups.filter((entry) => entry.id !== id)
  const fallback = state.routes.find((entry) => routeAvailable(state, entry))
  if (fallback) state.activeRouteId = fallback.id
  return clone(state)
}

/** Set the device's own master volume. Read-only devices reject honestly. */
async function setDeviceVolume(id: string, percent: number): Promise<OutputsState> {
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
function activeVolume(): VolumeChange {
  const state = ensureStore()
  const device = state.devices.find((entry) => entry.id === state.activeOutputId)
  if (device?.volumeWritable) {
    return {
      level: device.volumeLevel ?? 0,
      muted: Boolean(device.muted),
      path: device.transport === 'usb' ? 'usb' : 'hardware',
      deviceName: device.name,
    }
  }
  return {
    level: mockSoftwareLevel,
    muted: mockSoftwareMuted,
    path: 'software',
    deviceName: device?.name ?? null,
  }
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

async function getSoftwareVolume(): Promise<SoftwareVolumeState> {
  return { level: mockSoftwareLevel, active: false }
}

async function setSoftwareVolume(level: number): Promise<SoftwareVolumeState> {
  if (!Number.isFinite(level) || level < 0 || level > 1) {
    throw new OutputsApiError('software_volume.invalid', 'Software volume must be between 0 and 1.')
  }
  mockSoftwareLevel = level
  return { level, active: false }
}

/** Mute or unmute the device itself. */
async function setDeviceMute(id: string, muted: boolean): Promise<OutputsState> {
  const state = ensureStore()
  const device = outputDevice(state, id)
  if (!device.muteWritable) {
    throw new OutputsApiError('outputs.mute_unsupported', `${device.name} reports mute read-only.`)
  }
  device.muted = muted
  return clone(state)
}

/** Command name to mock handler, merged into the browser mock's dispatch. */
export const outputsCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  outputs_state: () => getOutputsState(),
  outputs_select_device: (args) => selectOutput(String(args.id)),
  outputs_set_default_profile: (args) =>
    setDefaultProfile(String(args.deviceId), (args.profileId as string | null) ?? null),
  outputs_set_follow_system: (args) => setFollowSystemOutput(Boolean(args.enabled)),
  outputs_set_fallback: (args) => setFallback(args.policy as FallbackPolicy),
  outputs_set_priority: (args) => setPriority(args.priority as PriorityOutput[]),
  outputs_set_return_when_reappears: (args) => setReturnWhenReappears(Boolean(args.enabled)),
  outputs_change_sample_rate: (args) => changeSampleRate(String(args.deviceId), Number(args.rate)),
  outputs_set_active_route: (args) => setActiveRoute(String(args.id)),
  outputs_save_route: (args) => saveRoute(args.draft as RouteDraft),
  outputs_delete_route: (args) => deleteRoute(String(args.id)),
  outputs_set_ab_pair: (args) => setAbPair(args.ids as string[]),
  outputs_switch_ab: () => switchAb(),
  outputs_set_group_destination_muted: (args) =>
    setGroupDestinationMuted(String(args.groupId), String(args.routeId), Boolean(args.muted)),
  outputs_set_group_destination_trim: (args) =>
    setGroupDestinationTrim(String(args.groupId), String(args.routeId), Number(args.trimDb)),
  outputs_set_group_playing: (args) => setGroupPlaying(String(args.groupId), Boolean(args.playing)),
  outputs_create_group: (args) => createGroup(String(args.name), args.routeIds as string[]),
  outputs_delete_group: (args) => deleteGroup(String(args.id)),
  outputs_set_device_volume: (args) => setDeviceVolume(String(args.deviceId), Number(args.percent)),
  outputs_set_device_mute: (args) => setDeviceMute(String(args.deviceId), Boolean(args.muted)),
  software_volume_get: () => getSoftwareVolume(),
  software_volume_set: (args) => setSoftwareVolume(Number(args.level)),
  devices_watch_start: () => undefined,
}
