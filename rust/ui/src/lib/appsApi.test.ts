import { beforeEach, describe, expect, it } from 'vitest'
import {
  addApp,
  addExclusion,
  getAppsState,
  removeApp,
  removeExclusion,
  resetAppsMock,
  runningAppCandidates,
  setAppLevel,
  setAppMuted,
  setDuckLevel,
  setDuckingEnabled,
} from './appsApi'

beforeEach(() => {
  resetAppsMock('mac', 'default')
})

describe('apps mock', () => {
  it('seeds the designed per-app rows and exclusions on macOS', async () => {
    const state = await getAppsState()
    expect(state.platform).toBe('mac')
    expect(state.permission).toBe('granted')
    expect(state.apps.map((app) => app.name)).toEqual(['Chrome', 'Spotify', 'Zoom', 'Slack'])
    expect(state.exclusions.map((entry) => entry.name)).toEqual([
      'Logic Pro',
      'Ableton Live',
      'REAPER',
    ])
    expect(state.exclusions.map((entry) => entry.status)).toEqual([
      'not-running',
      'applied',
      'not-running',
    ])
    expect(state.maxApps).toBe(8)
  })

  it('clamps attenuation-only levels to 0–100 and keeps mute independent', async () => {
    const high = await setAppLevel('com.google.Chrome', 140)
    expect(high.apps[0].level).toBe(100)

    const low = await setAppLevel('com.google.Chrome', -20)
    expect(low.apps[0].level).toBe(0)

    await setAppLevel('com.google.Chrome', 42)
    const muted = await setAppMuted('com.google.Chrome', true)
    expect(muted.apps[0].muted).toBe(true)
    expect(muted.apps[0].level).toBe(42)

    const restored = await setAppMuted('com.google.Chrome', false)
    expect(restored.apps[0].level).toBe(42)
  })

  it('adds a running app and an unknown identifier as waiting', async () => {
    const candidates = runningAppCandidates('mac')
    const safari = candidates.find((entry) => entry.name === 'Safari')
    expect(safari).toBeDefined()
    if (!safari) return

    const withSafari = await addApp(safari)
    expect(withSafari.apps.at(-1)).toMatchObject({
      name: 'Safari',
      identifier: 'com.apple.Safari',
      status: 'waiting',
      level: 100,
    })

    const withUnknown = await addApp({ identifier: 'com.vendor.pending' })
    expect(withUnknown.apps.at(-1)).toMatchObject({
      name: 'Pending',
      status: 'waiting',
    })
  })

  it('rejects malformed and duplicate identifiers', async () => {
    await expect(addApp({ identifier: 'not-an-app' })).rejects.toThrow(/dot is required/)
    await expect(addApp({ identifier: 'bad id' })).rejects.toThrow(/identifier like/)
    await expect(addApp({ identifier: 'com.google.Chrome' })).rejects.toThrow('Already added.')
  })

  it('caps the list at eight apps', async () => {
    for (let index = 0; index < 4; index += 1) {
      await addApp({ identifier: `com.test.app${index}` })
    }
    const full = await getAppsState()
    expect(full.apps).toHaveLength(8)
    await expect(addApp({ identifier: 'com.test.extra' })).rejects.toThrow(/up to 8 apps/)
  })

  it('removes an app level', async () => {
    const state = await removeApp('com.google.Chrome')
    expect(state.apps.map((entry) => entry.name)).not.toContain('Chrome')
  })

  it('adds and removes a DAW exclusion on macOS', async () => {
    const added = await addExclusion('com.test.daw', 'Test DAW')
    expect(added.exclusions.at(-1)).toMatchObject({
      name: 'Test DAW',
      identifier: 'com.test.daw',
      status: 'not-running',
    })
    const duplicate = await addExclusion('com.test.daw')
    expect(duplicate.exclusions).toHaveLength(added.exclusions.length)
    const removed = await removeExclusion(added.exclusions.at(-1)?.id ?? '')
    expect(removed.exclusions.map((entry) => entry.identifier)).not.toContain('com.test.daw')
  })

  it('rejects exclusions on Windows and Linux with the platform reason', async () => {
    resetAppsMock('win', 'default')
    await expect(addExclusion('com.test.daw')).rejects.toThrow(/Tier C/)
    resetAppsMock('linux', 'default')
    await expect(addExclusion('com.test.daw')).rejects.toThrow(/PipeWire/)
  })

  it('supports ducking level updates within bounds', async () => {
    const off = await setDuckingEnabled(false)
    expect(off.duckingEnabled).toBe(false)
    const level = await setDuckLevel(180)
    expect(level.duckLevel).toBe(100)
  })

  it('models empty and permission-denied states', async () => {
    resetAppsMock('mac', 'empty')
    const empty = await getAppsState()
    expect(empty.apps).toEqual([])
    expect(empty.exclusions).toEqual([])

    resetAppsMock('mac', 'permission')
    const denied = await getAppsState()
    expect(denied.permission).toBe('denied')
    await expect(addApp({ identifier: 'com.test.app' })).rejects.toThrow(/System Audio Recording/)
  })

  it('fails once in the error scenario so Retry can recover', async () => {
    resetAppsMock('mac', 'error')
    await expect(getAppsState()).rejects.toThrow(/Couldn’t list running apps/)
    const recovered = await getAppsState()
    expect(recovered.apps.length).toBeGreaterThan(0)
  })
})
