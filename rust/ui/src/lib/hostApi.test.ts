import { afterEach, describe, expect, it } from 'vitest'
import { hostPermissions } from './hostApi'

describe('host capabilities', () => {
  afterEach(() => {
    window.history.replaceState({}, '', '/')
  })

  it('reports live Correction on macOS and not on Linux or Windows', async () => {
    window.history.replaceState({}, '', '/?platform=mac')
    expect((await hostPermissions()).liveCorrection).toBe(true)
    window.history.replaceState({}, '', '/?platform=linux')
    expect((await hostPermissions()).liveCorrection).toBe(false)
    window.history.replaceState({}, '', '/?platform=win')
    expect((await hostPermissions()).liveCorrection).toBe(false)
  })
})
