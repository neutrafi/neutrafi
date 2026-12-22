import { beforeEach, describe, expect, it } from 'vitest'
import { playAsBefore, playOnMeasuredChannels } from './measuredChannels'
import { resetOutputsMock } from './mock'
import {
  deleteRoute,
  getOutputsState,
  routeInUse,
  selectOutput,
  setActiveRoute,
} from './outputsApi'
import { createDraft } from './survey'

/** A room measured on `Main Output`, on the two channels from `pair` on. */
function measuredOn(pair: number, outputUid = 'out-main') {
  const draft = createDraft()
  draft.setup = { ...draft.setup, output: 'Main Output', outputUid, outputPair: pair }
  return draft
}

async function playing() {
  const outputs = await getOutputsState()
  const route = routeInUse(outputs)
  return `${outputs.activeOutputId} ${route?.leftChannel}-${route?.rightChannel}`
}

beforeEach(() => resetOutputsMock('mac', 'default'))

describe('moving the sound to the measured channels', () => {
  it('uses a route of the output and goes back to the one before', async () => {
    const draft = measuredOn(4)
    const move = await playOnMeasuredChannels(draft)
    expect(move?.from?.id).toBe('route-main')
    expect((await getOutputsState()).activeRouteId).toBe('route-cue')
    expect(await playOnMeasuredChannels(draft), 'it is there already').toBeNull()

    expect(await playAsBefore(draft, move!)).toBe(true)
    expect((await getOutputsState()).activeRouteId).toBe('route-main')
  })

  it('makes a route when the output has none there, also to go back', async () => {
    const draft = measuredOn(6)
    expect(await playOnMeasuredChannels(draft)).not.toBeNull()
    expect(await playing()).toBe('out-main 7-8')

    for (const id of ['route-main', 'route-near', 'route-cue']) await deleteRoute(id)
    expect(await playAsBefore(draft, { from: null })).toBe(true)
    expect(await playing()).toBe('out-main 1-2')
  })

  it('leaves another output alone, and channels the output does not have', async () => {
    expect(await playOnMeasuredChannels(measuredOn(2, 'out-builtin'))).toBeNull()
    await expect(playOnMeasuredChannels(measuredOn(10))).rejects.toThrow('not on this device')
    expect(await playing()).toBe('out-main 1-2')
  })

  it('does not go back once the person chose another route or output', async () => {
    const draft = measuredOn(4)
    const move = await playOnMeasuredChannels(draft)
    await setActiveRoute('route-near')
    expect(await playAsBefore(draft, move!)).toBe(false)
    expect(await playing()).toBe('out-main 3-4')
    await selectOutput('out-builtin')
    expect(await playAsBefore(draft, move!)).toBe(false)
    expect((await getOutputsState()).activeOutputId).toBe('out-builtin')
  })
})
