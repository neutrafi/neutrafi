import { beforeEach, describe, expect, it } from 'vitest'
import { RUNNING_APPS, resetAppsMock } from '@/lib/mock'
import {
  addApp,
  addExclusion,
  getAppsState,
  hideApp,
  pinApp,
  removeApp,
  removeExclusion,
  setAppLevel,
  setAppMuted,
  setDuckLevel,
  setDuckingEnabled,
  unhideApp,
  unpinApp,
} from './appsApi'

beforeEach(() => {
  resetAppsMock('mac', 'default')
})

describe('apps mock', () => {
  it('seeds the designed per-app rows and exclusions on macOS', async () => {
    const state = await getAppsState()
    expect(state.platform).toBe('mac')
    expect(state.permission).toBe('granted')
    expect(state.apps.map((app) => app.name)).toEqual(['Chrome', 'Slack', 'Spotify', 'Zoom'])
    expect(state.hiddenApps).toEqual([])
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
    expect(state.capabilities?.maxLevel).toBe(200)
    resetAppsMock('linux', 'default')
    expect((await getAppsState()).capabilities?.maxLevel).toBe(150)
    resetAppsMock('win', 'default')
    expect((await getAppsState()).capabilities?.maxLevel).toBe(100)
    resetAppsMock('mac', 'default')
    expect(state).not.toHaveProperty('maxApps')
  })

  it('allows boosts to maxLevel and marks edits as changed', async () => {
    const high = await setAppLevel('com.google.Chrome', 240)
    expect(high.apps.find((app) => app.id === 'com.google.Chrome')?.level).toBe(200)

    const low = await setAppLevel('com.google.Chrome', -20)
    expect(low.apps.find((app) => app.id === 'com.google.Chrome')?.level).toBe(0)

    await setAppLevel('com.google.Chrome', 142)
    const muted = await setAppMuted('com.google.Chrome', true)
    const chrome = muted.apps.find((app) => app.id === 'com.google.Chrome')
    expect(chrome?.muted).toBe(true)
    expect(chrome?.level).toBe(142)
    expect(chrome?.changed).toBe(true)

    const restored = await setAppMuted('com.google.Chrome', false)
    expect(restored.apps.find((app) => app.id === 'com.google.Chrome')?.level).toBe(142)
  })

  it('adds a running app and an unknown identifier as pinned waiting', async () => {
    const candidates = RUNNING_APPS.mac
    const safari = candidates.find((entry) => entry.name === 'Safari')
    expect(safari).toBeDefined()
    if (!safari) return

    const withSafari = await addApp(safari)
    expect(withSafari.apps.find((app) => app.identifier === 'com.apple.Safari')).toMatchObject({
      name: 'Safari',
      status: 'waiting',
      level: 100,
      pinned: true,
      changed: false,
      playing: false,
    })

    const withUnknown = await addApp({ identifier: 'com.vendor.pending' })
    expect(withUnknown.apps.find((app) => app.identifier === 'com.vendor.pending')).toMatchObject({
      name: 'Pending',
      status: 'waiting',
    })
  })

  it('rejects leading space, control characters and overlong identifiers', async () => {
    await expect(addApp({ identifier: ' bad' })).rejects.toThrow(/1 to 256 characters/)
    await expect(addApp({ identifier: 'bad ' })).rejects.toThrow(/1 to 256/)
    await expect(addApp({ identifier: `bad\u0007id` })).rejects.toThrow(/1 to 256/)
    await expect(addApp({ identifier: 'a'.repeat(257) })).rejects.toThrow(/1 to 256/)
    await pinApp('com.google.Chrome')
    await expect(addApp({ identifier: 'com.google.Chrome' })).rejects.toThrow('Already added.')
  })

  it('adding a playing app pins it instead of rejecting it', async () => {
    const seeded = await getAppsState()
    expect(seeded.apps.find((app) => app.id === 'com.google.Chrome')?.pinned).toBe(false)
    const pinned = await addApp({ identifier: 'com.google.Chrome' })
    expect(pinned.apps.find((app) => app.id === 'com.google.Chrome')?.pinned).toBe(true)
  })

  it('has no limit of eight apps', async () => {
    for (let index = 0; index < 12; index += 1) {
      await addApp({ identifier: `com.test.app${index}` })
    }
    const state = await getAppsState()
    expect(state.apps).toHaveLength(16)
  })

  it('removes a saved level and keeps playing or pinned apps listed', async () => {
    const slack = await removeApp('com.google.Chrome')
    expect(slack.apps.find((app) => app.id === 'com.google.Chrome')).toMatchObject({
      level: 100,
      changed: false,
      playing: true,
    })
    const removed = await removeApp('slack.desktop')
    expect(removed.apps.map((entry) => entry.id)).not.toContain('slack.desktop')
  })

  it('pins, unpins, hides and shows again', async () => {
    const pinned = await pinApp('com.google.Chrome', 'Chrome')
    expect(pinned.apps.find((app) => app.id === 'com.google.Chrome')?.pinned).toBe(true)
    const unpinned = await unpinApp('com.google.Chrome')
    expect(unpinned.apps.find((app) => app.id === 'com.google.Chrome')?.pinned).toBe(false)

    const hidden = await hideApp('com.google.Chrome')
    expect(hidden.apps.map((entry) => entry.id)).not.toContain('com.google.Chrome')
    expect(hidden.hiddenApps.map((entry) => entry.id)).toContain('com.google.Chrome')
    expect(hidden.hiddenApps.find((app) => app.id === 'com.google.Chrome')?.pinned).toBe(false)

    const shown = await unhideApp('com.google.Chrome')
    expect(shown.hiddenApps).toHaveLength(0)
    expect(shown.apps.find((app) => app.id === 'com.google.Chrome')?.playing).toBe(true)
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
