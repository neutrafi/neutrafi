import { groupsNote, supportsGroups } from '../platform'
import type { OutputsState } from '../outputsApi'
import { clone, ensureStore } from './outputsState'
import {
  OutputsApiError,
  findRoute,
  newId,
  outputDevice,
  playDevice,
  routeAvailable,
} from './outputsRoutes'
import { playOn } from './sounds'

export async function setAbPair(ids: string[]): Promise<OutputsState> {
  const state = ensureStore()
  const unique = [...new Set(ids)]
  if (unique.length > 2) {
    throw new OutputsApiError('outputs.ab_pair_size', 'Select at most two routes.')
  }
  for (const id of unique) findRoute(state, id)
  state.abPair = unique
  return clone(state)
}

export async function switchAb(): Promise<OutputsState> {
  const state = ensureStore()
  if (state.abPair.length !== 2) {
    throw new OutputsApiError(
      'outputs.ab_pair_size',
      'Select exactly two routes to enable Compare.',
    )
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
  playDevice(state, target.deviceId)
  return clone(state)
}

export async function setGroupDestinationMuted(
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

export async function setGroupDestinationTrim(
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

export async function setGroupPlaying(groupId: string, playing: boolean): Promise<OutputsState> {
  const state = ensureStore()
  const group = state.groups.find((entry) => entry.id === groupId)
  if (!group) throw new OutputsApiError('outputs.group_not_found', 'That group no longer exists.')
  if (group.error) {
    throw new OutputsApiError(
      'outputs.group_clock_mismatch',
      'Devices disagree on sample rate. Resolve the clock first.',
    )
  }
  for (const entry of state.groups) entry.playing = playing && entry === group
  if (playing) playOn(groupId)
  else if (state.activeOutputId) playOn(state.activeOutputId)
  return clone(state)
}

export async function createGroup(name: string, routeIds: string[]): Promise<OutputsState> {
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
  const state = ensureStore()
  const group = state.groups.find((entry) => entry.id === id)
  if (!group) throw new OutputsApiError('outputs.group_not_found', 'That group no longer exists.')
  const ownedActive =
    state.activeRouteId !== null &&
    group.destinations.some((entry) => entry.routeId === state.activeRouteId)
  state.groups = state.groups.filter((entry) => entry.id !== id)
  if (group.playing && state.activeOutputId) playOn(state.activeOutputId)
  if (ownedActive) {
    const fallback = state.routes.find((entry) => routeAvailable(state, entry))
    state.activeRouteId = fallback?.id ?? null
  }
  return clone(state)
}
