import { describe, expect, it } from 'vitest'
import type { MeasureInputDevice } from '@/lib/measureApi'
import { STEP_INDEX } from './flow'
import { createSurveyEngineCore } from './engine'
import { OUTPUT_CHANGED, surveyReducer, type SurveyAction } from './reducer'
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

  it('does not matter to a survey that a phone records', () => {
    const measuring = surveyAt(STEP_INDEX.measure, umik)
    const devicesLoaded: SurveyAction = { type: 'devicesLoaded', devices: [builtIn] }
    const usesPhone: SurveyAction = { type: 'setSetup', patch: { micSource: 'phone' } }
    const phone = surveyReducer(surveyReducer(measuring, usesPhone), devicesLoaded)
    expect(phone.pendingInput).toBeNull()
    // Nor does the question stay when a phone takes over from the mic that vanished.
    const paused = surveyReducer(measuring, devicesLoaded)
    expect(paused.pendingInput).not.toBeNull()
    expect(surveyReducer(paused, usesPhone).pendingInput).toBeNull()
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

describe('a chosen output that vanishes', () => {
  const speakers = device('spk', 'MacBook Speakers', true)
  const headphones = device('hp', 'USB Headphones')

  /** A survey on `stepIndex` whose chosen output is `uid`, last named `name`. */
  function outputAt(stepIndex: number, uid: string, name: string) {
    const base = createInitialState(createDraft())
    const draft = { ...base.draft, setup: { ...base.draft.setup, output: name, outputUid: uid } }
    return { ...base, draft, stepIndex }
  }

  it('mid-survey pauses and keeps the old output until confirmed', () => {
    const state = surveyReducer(outputAt(STEP_INDEX.measure, 'spk', 'MacBook Speakers'), {
      type: 'devicesLoaded',
      devices: [device('umik', 'UMIK-1')],
      outputUid: 'hp',
      outputChannels: 2,
    })
    expect(state.pendingOutput).toEqual({
      from: 'MacBook Speakers',
      to: { uid: 'hp', name: '', outputChannels: 2 },
    })
    expect(state.draft.setup.outputUid).toBe('spk')
    expect(state.draft.setup.output).toBe('MacBook Speakers')
  })

  it('names the replacement from the device list when it is there', () => {
    const state = surveyReducer(outputAt(STEP_INDEX.measure, 'spk', 'MacBook Speakers'), {
      type: 'devicesLoaded',
      devices: [headphones],
      outputUid: 'hp',
      outputChannels: 2,
    })
    expect(state.pendingOutput?.to.name).toBe('USB Headphones')
  })

  it('names an output-only replacement from the name the system reports', () => {
    const state = surveyReducer(outputAt(STEP_INDEX.measure, 'spk', 'MacBook Speakers'), {
      type: 'devicesLoaded',
      devices: [speakers],
      outputUid: 'hdmi',
      outputChannels: 2,
      outputName: 'LG TV',
    })
    expect(state.pendingOutput?.to.name).toBe('LG TV')
  })

  it('clears the pause when the chosen output is back or confirmed', () => {
    const paused = surveyReducer(outputAt(STEP_INDEX.measure, 'spk', 'MacBook Speakers'), {
      type: 'devicesLoaded',
      devices: [speakers],
      outputUid: 'hp',
      outputChannels: 2,
    })
    expect(surveyReducer(paused, { type: 'outputSwapResolved' }).pendingOutput).toBeNull()
    const back = surveyReducer(paused, {
      type: 'devicesLoaded',
      devices: [speakers],
      outputUid: 'spk',
      outputChannels: 2,
    })
    expect(back.pendingOutput).toBeNull()
  })

  it('starts the new output without the swap and the speaker check of the old one', async () => {
    const { draft } = outputAt(STEP_INDEX.measure, 'spk', 'MacBook Speakers')
    const engine = createSurveyEngineCore({
      persist: false,
      initialDraft: {
        ...draft,
        step: 'measure',
        speakerCheck: 'found',
        setup: { ...draft.setup, outputSwapped: true },
      },
      providers: {
        listInputs: async () => [device('umik', 'UMIK-1')],
        defaultOutput: async () => ({ uid: 'hdmi', outputChannels: 2, name: 'LG TV' }),
      },
    })
    engine.resumeSurvey()
    await engine.loadDevices()
    engine.confirmOutput()

    const state = engine.getState()
    expect(state.draft.setup).toMatchObject({ outputUid: 'hdmi', outputSwapped: false })
    expect(state.stepIndex).toBe(STEP_INDEX.setup)
    expect(state.draft.speakerCheck).toBe('skipped')
    expect(state.error).toBe(OUTPUT_CHANGED)
  })

  it('on the Setup step the new output is picked without a pause', () => {
    const state = surveyReducer(outputAt(STEP_INDEX.setup, 'spk', 'MacBook Speakers'), {
      type: 'devicesLoaded',
      devices: [headphones],
      outputUid: 'hp',
      outputChannels: 2,
    })
    expect(state.pendingOutput).toBeFalsy()
    expect(state.draft.setup.outputUid).toBe('hp')
  })
})
