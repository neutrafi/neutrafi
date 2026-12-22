import { sampleRateNote, supportsSampleRateChange } from '../platform'
import type {
  AudioDevice,
  OutputRoute,
  OutputsState,
  PriorityOutput,
  RouteDraft,
} from '../outputsApi'
import type { FallbackPolicy } from '../outputsApi'
import { clone, ensureStore } from './outputsState'
import { SAMPLE_RATES } from '../outputsApi'
import { playOn } from './sounds'

export function outputDevice(state: OutputsState, id: string): AudioDevice {
  const device = state.devices.find((entry) => entry.id === id)
  if (!device || device.kind !== 'output') {
    throw new OutputsApiError('outputs.device_not_found', 'That output is not connected.')
  }
  return device
}

export function findRoute(state: OutputsState, id: string): OutputRoute {
  const route = state.routes.find((entry) => entry.id === id)
  if (!route) throw new OutputsApiError('outputs.route_not_found', 'That route no longer exists.')
  return route
}

function routeAvailable(state: OutputsState, route: OutputRoute): boolean {
  if (route.unavailable) return false
  const device = state.devices.find((entry) => entry.id === route.deviceId)
  return Boolean(device?.connected)
}

function requireAvailable(state: OutputsState, route: OutputRoute): void {
  if (routeAvailable(state, route)) return
  const device = state.devices.find((entry) => entry.id === route.deviceId)
  const why = device?.connected
    ? `it needs channels ${route.leftChannel} and ${route.rightChannel}, and ${device.name} has ${device.channels}`
    : 'its device is not connected'
  throw new OutputsApiError(
    'outputs.route_unavailable',
    `${route.name} cannot play: ${why}. Rebind this route first.`,
  )
}

export function newId(prefix: string): string {
  return `${prefix}-${Math.random().toString(36).slice(2, 9)}`
}

export class OutputsApiError extends Error {
  readonly code: string

  constructor(code: string, message: string) {
    super(message)
    this.name = 'OutputsApiError'
    this.code = code
  }
}

/** The route each output was used with last, by device id. */
export const lastRoutes = new Map<string, string>()

/** The route an output comes back with: its last one, or else the first it can play. */
function routeOfOutput(state: OutputsState, deviceId: string): OutputRoute | undefined {
  const usable = state.routes.filter(
    (route) => route.deviceId === deviceId && routeAvailable(state, route),
  )
  return usable.find((route) => route.id === lastRoutes.get(deviceId)) ?? usable[0]
}

/** The user takes this route, which is the last one of its output from now on. */
export function takeRoute(state: OutputsState, route: OutputRoute): void {
  requireAvailable(state, route)
  state.activeRouteId = route.id
  lastRoutes.set(route.deviceId, route.id)
  playDevice(state, route.deviceId)
}

/** Sound plays on this device from now on, and on no group. */
function playDevice(state: OutputsState, id: string): void {
  state.activeOutputId = id
  for (const group of state.groups) group.playing = false
  playOn(id)
}

export async function selectOutput(id: string): Promise<OutputsState> {
  const state = ensureStore()
  const device = outputDevice(state, id)
  if (!device.connected) {
    throw new OutputsApiError('outputs.device_missing', 'That output is disconnected.')
  }
  playDevice(state, id)

  let route = routeOfOutput(state, id)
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

export async function setFollowSystemOutput(enabled: boolean): Promise<OutputsState> {
  const state = ensureStore()
  state.followSystemOutput = enabled
  return clone(state)
}

export async function setFallback(policy: FallbackPolicy): Promise<OutputsState> {
  const state = ensureStore()
  state.fallback = policy
  return clone(state)
}

export async function setPriority(priority: PriorityOutput[]): Promise<OutputsState> {
  const state = ensureStore()
  state.priority = priority.map((entry) => ({ ...entry }))
  return clone(state)
}

export async function setReturnWhenReappears(enabled: boolean): Promise<OutputsState> {
  const state = ensureStore()
  state.returnWhenReappears = enabled
  return clone(state)
}

export async function changeSampleRate(deviceId: string, rate: number): Promise<OutputsState> {
  const state = ensureStore()
  if (!supportsSampleRateChange(state.platform)) {
    throw new OutputsApiError('outputs.sample_rate_unsupported', sampleRateNote(state.platform))
  }
  if (state.surveyActive) {
    throw new OutputsApiError('outputs.survey_active', 'Finish or exit the measurement first.')
  }
  // Linux: zero is the system's choice (SYSTEM_DEFAULT), which removes Neutrafi's setting.
  const systemDefault = state.platform === 'linux' && rate === 0
  if (!systemDefault && !SAMPLE_RATES.includes(rate as (typeof SAMPLE_RATES)[number])) {
    throw new OutputsApiError('outputs.sample_rate_invalid', 'That sample rate is not supported.')
  }
  const device = outputDevice(state, deviceId)
  if (!device.connected) {
    throw new OutputsApiError('outputs.device_missing', 'That output is disconnected.')
  }
  if (!systemDefault) device.sampleRate = rate
  return clone(state)
}

export async function setActiveRoute(id: string): Promise<OutputsState> {
  const state = ensureStore()
  takeRoute(state, findRoute(state, id))
  return clone(state)
}

export async function saveRoute(draft: RouteDraft): Promise<OutputsState> {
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
  const state = ensureStore()
  if (state.routes.length <= 1) {
    throw new OutputsApiError('outputs.last_route', 'The last route cannot be deleted.')
  }
  findRoute(state, id)
  state.routes = state.routes.filter((entry) => entry.id !== id)
  state.comparePair = state.comparePair.filter((entry) => entry !== id)
  if (state.activeRouteId === id) {
    // The sound stays on its device: the next route of it, or none for channels 1-2.
    state.activeRouteId = routeOfOutput(state, state.activeOutputId ?? '')?.id ?? null
  }
  for (const group of state.groups) {
    group.destinations = group.destinations.filter((entry) => entry.routeId !== id)
  }
  state.groups = state.groups.filter((group) => group.destinations.length >= 2)
  return clone(state)
}
