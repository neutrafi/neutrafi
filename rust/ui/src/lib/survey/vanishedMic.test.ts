import { describe, expect, it } from 'vitest'
import type { MeasureInputDevice } from '@/lib/measureApi'
import { STEP_INDEX } from './flow'
import { surveyReducer } from './reducer'
import { createInitialState } from './selectors'
import { createDraft } from './draft'

const device = (uid: string, name: string, isDefault = false): MeasureInputDevice => ({
  uid,
  name,
  inputChannels: 2,
  outputChannels: 0,
  transport: 'usb',
  nominalSampleRate: 48000,
  availableSampleRates: [48000],
  isDefault,
})

/** A survey on `stepIndex` whose chosen mic is `chosen`. */
function surveyAt(stepIndex: number, chosen: MeasureInputDevice) {
  const base = createInitialState(createDraft())
  const draft = {
    ...base.draft,
    setup: { ...base.draft.setup, input: chosen.name, inputUid: chosen.uid },
  }
  return { ...base, draft, stepIndex }
}

describe('a chosen mic that vanishes', () => {
  const umik = device('umik', 'UMIK-1')
  const builtIn = device('builtin', 'Built-in Microphone', true)

  it('mid-survey pauses on the replacement instead of swapping silently', () => {
    const state = surveyReducer(surveyAt(STEP_INDEX.measure, umik), {
      type: 'devicesLoaded',
      devices: [builtIn],
    })
    expect(state.pendingInput).toEqual({ from: 'UMIK-1', to: builtIn })
    expect(state.draft.setup.inputUid).toBe('umik')
    expect(state.draft.setup.input).toBe('UMIK-1')
  })

  it('confirming the replacement clears the pause', () => {
    const paused = surveyReducer(surveyAt(STEP_INDEX.measure, umik), {
      type: 'devicesLoaded',
      devices: [builtIn],
    })
    const resolved = surveyReducer(paused, { type: 'inputSwapResolved' })
    expect(resolved.pendingInput).toBeNull()
  })

  it('on the Setup step the replacement is picked without a pause', () => {
    const state = surveyReducer(surveyAt(STEP_INDEX.setup, umik), {
      type: 'devicesLoaded',
      devices: [builtIn],
    })
    expect(state.pendingInput).toBeFalsy()
    expect(state.draft.setup.inputUid).toBe('builtin')
  })

  it('a mic that is still there is not paused', () => {
    const state = surveyReducer(surveyAt(STEP_INDEX.measure, umik), {
      type: 'devicesLoaded',
      devices: [umik, builtIn],
    })
    expect(state.pendingInput).toBeNull()
    expect(state.draft.setup.inputUid).toBe('umik')
  })
})
