import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { defaultSettings } from '@/lib/eq'
import { resetMockBackend } from '@/lib/mock'
import { selectOutput, setGroupPlaying } from '@/lib/outputsApi'
import { copyOutputSound, forgetOutputSound, outputSounds, setOutputTarget } from '@/lib/soundsApi'
import type { TargetRef } from '@/types'
import { resetOutputsMock } from './outputsState'

const bass: TargetRef = { preset: 'preference' }

describe('the sound of each output in the preview', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock('mac', 'default')
  })

  it('plays the sound of the output that is chosen', async () => {
    const changed = vi.fn()
    const off = await api.subscribe('correction://changed', changed)
    await api.setSettings({ ...defaultSettings(), preampDb: -6 })

    await selectOutput('out-builtin')
    expect((await api.getState()).settings).toEqual(defaultSettings())
    expect((await api.profileList()).activeId).toBe('flat')
    expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ output: 'out-builtin' }))

    await selectOutput('out-main')
    expect((await api.getState()).settings.preampDb).toBe(-6)
    expect((await api.profileList()).activeId).toBe('studio-room')
    off()
  })

  it('gives a group its own sound and returns to the output before it', async () => {
    await api.setSettings({ ...defaultSettings(), preampDb: -6 })
    await setGroupPlaying('group-studio', true)
    expect(await api.getState()).toMatchObject({
      output: 'group-studio',
      settings: { preampDb: 0 },
    })
    await setGroupPlaying('group-studio', false)
    expect(await api.getState()).toMatchObject({ output: 'out-main', settings: { preampDb: -6 } })
  })

  it('changes an output that does not play without touching the one that does', async () => {
    await api.profileActivate('flat')
    await api.profileActivate('studio-room', 'out-builtin')
    await setOutputTarget('out-builtin', bass)
    const { playing, sounds } = await outputSounds()
    expect(playing).toBe('out-main')
    expect(sounds['out-builtin']).toMatchObject({ correction: 'studio-room', target: bass })
    expect(sounds['out-main'].target).toEqual({ preset: 'flat' })
    expect((await api.profileList()).activeId).toBe('flat')
  })

  it('copies the target and the EQ, never the correction', async () => {
    await setOutputTarget('out-main', bass)
    await api.setSettings({ ...defaultSettings(), preampDb: -6 })
    const { sounds } = await copyOutputSound('out-main', 'out-hdmi')
    expect(sounds['out-hdmi']).toMatchObject({
      correction: null,
      target: bass,
      eq: { preampDb: -6 },
    })
  })

  it('forgets an output, and lists one that does not play no more', async () => {
    await api.profileActivate('studio-room', 'out-builtin')
    await api.setSettings({ ...defaultSettings(), preampDb: -6 })
    expect((await forgetOutputSound('out-builtin')).sounds).not.toHaveProperty('out-builtin')
    expect((await api.getState()).settings.preampDb).toBe(-6)

    const { sounds } = await forgetOutputSound('out-main')
    expect(sounds['out-main']).toMatchObject({ correction: null, eq: defaultSettings() })
    expect((await api.profileList()).activeId).toBe('flat')
  })

  it('leaves the outputs of a deleted profile without a correction', async () => {
    const copy = await api.profileCreate({ ...(await api.profileGet('studio-room')), id: 'desk' })
    await api.profileActivate(copy.id, 'out-builtin')
    await api.profileDelete(copy.id)
    expect((await outputSounds()).sounds['out-builtin'].correction).toBeNull()
  })
})
