import { beforeEach, describe, expect, it } from 'vitest'
import { mockInvoke, mockListen, resetMockBackend, resetOutputsMock } from './mock'
import type { VolumeChange } from './volumeApi'
import { getOnboarding, resetOnboarding } from '@/onboarding/onboardingStore'
import {
  changeSampleRate,
  connectionPrefix,
  createGroup,
  deleteGroup,
  deleteRoute,
  getOutputsState,
  saveRoute,
  selectOutput,
  setComparePair,
  setActiveRoute,
  setGroupDestinationMuted,
  setGroupDestinationTrim,
  setGroupPlaying,
  switchPair,
} from './outputsApi'

beforeEach(() => {
  resetOutputsMock('mac', 'default')
})

describe('volume commands mock', () => {
  it('toggles mute on the active output and keeps its level', async () => {
    expect(await mockInvoke('volume_toggle_mute')).toMatchObject({ muted: true, level: 0.68 })
    expect(await mockInvoke('volume_toggle_mute')).toMatchObject({ muted: false, level: 0.68 })
  })

  it('moves software volume for an output without a volume control', async () => {
    await selectOutput('out-builtin')
    const change = await mockInvoke<VolumeChange>('volume_set', { level: 0.98 })
    expect(change).toMatchObject({
      path: 'software',
      deviceName: 'MacBook Pro Speakers',
      deviceId: 'out-builtin',
    })
    expect(change.level).toBeCloseTo(0.98)
    expect(await mockInvoke('volume_get')).toMatchObject({ level: change.level })
    expect(await mockInvoke('volume_toggle_mute')).toMatchObject({ path: 'software', muted: true })
  })

  it('reports a software volume as adjustable only while audio runs, like the desktop', async () => {
    resetMockBackend()
    await selectOutput('out-builtin')
    expect(await mockInvoke('volume_get')).toMatchObject({ path: 'software', adjustable: false })
    const heard: unknown[] = []
    const off = mockListen('volume://changed', (change) => heard.push(change))
    await mockInvoke('start_audio')
    off()
    expect(heard).toEqual([expect.objectContaining({ path: 'software', adjustable: true })])
    expect(await mockInvoke('volume_get')).toMatchObject({ adjustable: true })
    resetMockBackend()
  })

  it('reads and sets the active output volume through volume_get and volume_set', async () => {
    expect(await mockInvoke<VolumeChange>('volume_get')).toMatchObject({
      level: 0.68,
      path: 'usb',
      deviceId: 'out-main',
    })
    expect(await mockInvoke<VolumeChange>('volume_set', { level: 0.42 })).toMatchObject({
      level: 0.42,
      deviceId: 'out-main',
    })
    await expect(mockInvoke('volume_set', { level: 1.4 })).rejects.toMatchObject({
      code: 'volume.invalid',
    })
    await selectOutput('out-builtin')
    // Meant for the output before, as in the desktop.
    await mockInvoke('volume_set', { level: 0.9, deviceId: 'out-main' })
    expect(await mockInvoke('volume_get')).not.toMatchObject({ level: 0.9 })
    expect(await mockInvoke<VolumeChange>('volume_set', { level: 0.3 })).toMatchObject({
      level: 0.3,
      path: 'software',
      deviceId: 'out-builtin',
    })
  })
})

describe('outputs mock', () => {
  it('seeds devices, routes, compare pair and the experimental group', async () => {
    const state = await getOutputsState()
    expect(state.platform).toBe('mac')
    expect(state.devices.map((device) => device.name)).toEqual([
      'Main Output',
      'MacBook Pro Speakers',
      'HDMI Display Audio',
      'Volt 2 Input',
    ])
    expect(state.routes.map((route) => route.name)).toEqual([
      'Main Monitors',
      'Nearfields',
      'Cue Mix',
    ])
    expect(state.comparePair).toEqual(['route-main', 'route-near'])
    expect(state.groups[0]).toMatchObject({ name: 'Studio pair', playing: false })
  })

  it('selects an output and auto-creates a stereo 1–2 route when needed', async () => {
    const state = await selectOutput('out-builtin')
    expect(state.activeOutputId).toBe('out-builtin')
    const created = state.routes.find((route) => route.deviceId === 'out-builtin')
    expect(created).toMatchObject({ leftChannel: 1, rightChannel: 2, mode: 'stereo' })
    expect(state.activeRouteId).toBe(created?.id)
  })

  it('brings an output back with its last used route', async () => {
    const comeBack = async () => {
      await selectOutput('out-builtin')
      return (await selectOutput('out-main')).activeRouteId
    }
    expect(await comeBack()).toBe('route-main')
    await setActiveRoute('route-cue')
    expect(await comeBack()).toBe('route-cue')
    await switchPair()
    expect(await comeBack()).toBe('route-main')
    await setActiveRoute('route-cue')
    expect((await deleteRoute('route-cue')).activeRouteId).toBe('route-main')
    expect(await comeBack()).toBe('route-main')
  })

  it('changes the sample rate on macOS only', async () => {
    const state = await changeSampleRate('out-main', 96_000)
    expect(state.devices.find((device) => device.id === 'out-main')?.sampleRate).toBe(96_000)

    resetOutputsMock('win', 'default')
    await expect(changeSampleRate('out-main', 96_000)).rejects.toThrow(/OS sound settings/)

    resetOutputsMock('mac', 'survey')
    await expect(changeSampleRate('out-main', 96_000)).rejects.toThrow(
      'Finish or exit the measurement first.',
    )
  })

  it('validates and saves route edits', async () => {
    await expect(
      saveRoute({
        id: 'route-main',
        name: '  ',
        deviceId: 'out-main',
        leftChannel: 1,
        rightChannel: 2,
        mode: 'stereo',
        trimDb: 0,
        balance: 0,
      }),
    ).rejects.toThrow('Give the route a name.')

    await expect(
      saveRoute({
        id: 'route-main',
        name: 'Main Monitors',
        deviceId: 'out-main',
        leftChannel: 2,
        rightChannel: 2,
        mode: 'stereo',
        trimDb: 0,
        balance: 0,
      }),
    ).rejects.toThrow('Choose different channels')

    const edited = await saveRoute({
      id: 'route-main',
      name: 'Main Monitors A',
      deviceId: 'out-main',
      leftChannel: 1,
      rightChannel: 2,
      mode: 'mono',
      trimDb: 40,
      balance: 100,
    })
    const route = edited.routes.find((entry) => entry.id === 'route-main')
    expect(route).toMatchObject({ name: 'Main Monitors A', mode: 'mono', trimDb: 12, balance: 50 })
  })

  it('creates a route and refuses to delete the last one', async () => {
    const created = await saveRoute({
      name: 'Cue B',
      deviceId: 'out-main',
      leftChannel: 7,
      rightChannel: 8,
      mode: 'stereo',
      trimDb: -2.5,
      balance: 12,
    })
    expect(created.routes).toHaveLength(4)

    await deleteRoute('route-near')
    await deleteRoute('route-cue')
    const state = await deleteRoute('route-main')
    expect(state.routes).toHaveLength(1)
    await expect(deleteRoute(state.routes[0].id)).rejects.toThrow('last route')
  })

  it('switches the compare pair and reports a disconnected member', async () => {
    const switched = await switchPair()
    expect(switched.activeRouteId).toBe('route-near')

    const single = await setComparePair(['route-main'])
    expect(single.comparePair).toEqual(['route-main'])
    await expect(switchPair()).rejects.toThrow('Select exactly two routes to enable Compare.')
    const none = await setComparePair([])
    expect(none.comparePair).toEqual([])
    await expect(setComparePair(['route-main', 'route-near', 'route-cue'])).rejects.toThrow(
      'Select at most two routes.',
    )
    await expect(setActiveRoute('route-cue')).resolves.toBeTruthy()

    resetOutputsMock('mac', 'missing')
    await expect(switchPair()).rejects.toThrow('its device is not connected')
  })

  it('mutates group destination mute and trim', async () => {
    const muted = await setGroupDestinationMuted('group-studio', 'route-near', true)
    expect(
      muted.groups[0].destinations.find((entry) => entry.routeId === 'route-near')?.muted,
    ).toBe(true)

    const trimmed = await setGroupDestinationTrim('group-studio', 'route-near', 30)
    expect(
      trimmed.groups[0].destinations.find((entry) => entry.routeId === 'route-near')?.trimDb,
    ).toBe(0)
  })

  it('blocks group playback on a clock mismatch and deletes groups', async () => {
    resetOutputsMock('mac', 'group-error')
    await expect(setGroupPlaying('group-studio', true)).rejects.toThrow(/sample rate/)
    const removed = await deleteGroup('group-studio')
    expect(removed.groups).toEqual([])
  })

  it('creates groups only on macOS with a shared clock', async () => {
    const created = await createGroup('Studio pair 2', ['route-main', 'route-near'])
    expect(created.groups.at(-1)).toMatchObject({ name: 'Studio pair 2', sampleRate: 48_000 })

    resetOutputsMock('win', 'default')
    await expect(createGroup('Nope', ['route-main', 'route-near'])).rejects.toThrow(/macOS only/)

    resetOutputsMock('mac', 'default')
    const withBuiltin = await selectOutput('out-builtin')
    const builtinRoute = withBuiltin.routes.find((route) => route.deviceId === 'out-builtin')
    expect(builtinRoute).toBeDefined()
    if (!builtinRoute) return
    await changeSampleRate('out-builtin', 44_100)
    await expect(createGroup('Mixed clock', ['route-main', builtinRoute.id])).rejects.toThrow(
      /disagree on sample rate/,
    )
  })

  it('models empty, missing and error states', async () => {
    resetOutputsMock('mac', 'empty')
    const empty = await getOutputsState()
    expect(empty.devices).toEqual([])
    expect(empty.routes).toEqual([])
    expect(empty.activeOutputId).toBeNull()

    resetOutputsMock('mac', 'missing')
    const missing = await getOutputsState()
    expect(missing.devices.find((device) => device.id === 'out-main')?.connected).toBe(false)
    expect(missing.activeOutputId).toBe('out-builtin')
    expect(missing.routes.every((route) => route.unavailable)).toBe(true)

    resetOutputsMock('mac', 'error')
    await expect(getOutputsState()).rejects.toThrow(/Couldn’t enumerate audio devices/)
    await expect(getOutputsState()).resolves.toBeTruthy()
  })

  it('counts any chosen output as the setup step "Choose your output"', async () => {
    resetOnboarding()
    await getOutputsState()
    expect(getOnboarding().outputConfirmed).toBe(false)
    await selectOutput('out-builtin')
    expect(getOnboarding().outputConfirmed).toBe(true)
  })

  it('keeps what another window saved about the setup', async () => {
    resetOnboarding()
    const key = 'neutrafi.onboarding.v1'
    const saved = () => JSON.parse(localStorage.getItem(key)!) as object
    // The main window finishes the setup; this is the tray window.
    localStorage.setItem(key, JSON.stringify({ ...saved(), wizardDone: true }))
    await selectOutput('out-builtin')
    expect(saved()).toMatchObject({ wizardDone: true, outputConfirmed: true })
    expect(getOnboarding().wizardDone).toBe(true)

    localStorage.setItem(key, JSON.stringify({ ...saved(), checklistDismissed: true }))
    window.dispatchEvent(new StorageEvent('storage', { key }))
    expect(getOnboarding().checklistDismissed).toBe(true)
  })

  it('names connections alike for outputs and microphones', () => {
    expect(connectionPrefix({ transport: 'builtin' })).toBe('Built-in · ')
    expect(connectionPrefix({ transport: 'builtIn' })).toBe('Built-in · ')
    expect(connectionPrefix({ transport: 'fireWire' })).toBe('FireWire · ')
    expect(connectionPrefix({ transport: 'unknown' })).toBe('')
  })
})
