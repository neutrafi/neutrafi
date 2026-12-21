import { afterEach, describe, expect, it } from 'vitest'
import { hostPermissions } from './hostApi'

describe('host capabilities', () => {
  afterEach(() => {
    window.history.replaceState({}, '', '/')
  })

  it('reports live Correction and room measurement on every desktop platform', async () => {
    window.history.replaceState({}, '', '/?platform=mac')
    expect((await hostPermissions()).liveCorrection).toBe(true)
    expect((await hostPermissions()).roomMeasurement).toBe(true)
    window.history.replaceState({}, '', '/?platform=linux')
    expect((await hostPermissions()).liveCorrection).toBe(true)
    expect((await hostPermissions()).roomMeasurement).toBe(true)
    window.history.replaceState({}, '', '/?platform=win')
    expect((await hostPermissions()).liveCorrection).toBe(true)
    expect((await hostPermissions()).roomMeasurement).toBe(true)
    expect((await hostPermissions()).bitPerfect).toBe(false)
  })
})
