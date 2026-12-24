import { describe, expect, it, vi } from 'vitest'
import { ApiError } from '@/lib/api'
import { mockInvoke, buildAnalysis, createMockSurveyEngine } from '@/lib/mock'
import { testLevelDbfs } from '@/lib/levelPrompts'
import {
  STEP_INDEX,
  type SurveyChannel,
  canContinue,
  capturedPoints,
  stopRule,
  type AnalysisResult,
  createDraft,
  type CaptureSummary,
  type LevelReading,
  type MeasureInputDevice,
  type SurveyCapture,
  type SurveyDraft,
  type SurveyPoint,
  type SurveyProviders,
} from '@/lib/survey'

const DEVICES: MeasureInputDevice[] = [
  {
    uid: 'test-usb-mic',
    name: 'Test USB mic',
    inputChannels: 1,
    outputChannels: 0,
    transport: 'usb',
    nominalSampleRate: 48_000,
    availableSampleRates: [48_000],
    isDefault: true,
  },
]

const GOOD_LEVEL: LevelReading = {
  state: 'good',
  levelDb: -18.2,
  noiseFloorDb: -64,
  snrDb: 46,
  clipping: 'none',
  driftMs: 0,
  title: 'Room is quiet enough.',
  fix: 'Keep the mic where the seat is.',
}

const QUIET_LEVEL: LevelReading = {
  ...GOOD_LEVEL,
  state: 'too-quiet',
  levelDb: -51.4,
  snrDb: 16.6,
  title: 'The mic hears almost nothing.',
  fix: 'Raise the interface gain or choose another input.',
}

function captureFor(point: SurveyPoint, channel: SurveyChannel): SurveyCapture {
  return {
    handle: `survey-test/${point.id}/${channel}`,
    pointId: point.id,
    label: point.note ?? `Spot ${point.label}`,
    channel,
    sampleRate: 48_000,
    preview: [
      { hz: 20, db: 4 },
      { hz: 1_000, db: 0 },
      { hz: 20_000, db: -4 },
    ],
    peakDb: -8.2,
    levelDb: channel === 'right' ? -24.2 : -18.4,
    directDelayMs: channel === 'right' ? 3.4 : 3.2,
    snrDb: 44,
    rt60S: 0.32,
    driftPpm: 2.4,
    driftWarning: null,
    clipped: false,
  }
}

function baseState(engine: ReturnType<typeof createMockSurveyEngine>) {
  engine.startSurvey()
  for (let step = 0; step < 4; step += 1) {
    if (engine.getState().stepIndex === STEP_INDEX.levels) engine.setLevelState('good')
    engine.next()
  }
  return engine.getState()
}

function captureSummary(
  point: SurveyPoint,
  warnings: CaptureSummary['warnings'] = [],
): CaptureSummary {
  return {
    pointId: point.id,
    accepted: true,
    message: `Spot ${point.label} accepted · 44 dB SNR`,
    sampleRate: 48_000,
    directDelayMs: 3.2,
    snrDb: 44,
    rt60S: 0.32,
    driftPpm: 2.4,
    clipped: false,
    tooQuiet: false,
    warnings,
  }
}

describe('measurement command mocks', () => {
  it('answers inputs, output, permission and cancel like the desktop', async () => {
    const inputs = await mockInvoke<Array<{ name: string }>>('measure_list_inputs')
    expect(inputs.map((device) => device.name)).toEqual(['UMIK-1', 'Volt 2', 'Built-in microphone'])
    expect(await mockInvoke('measure_default_output')).toEqual({
      uid: 'mock-system-output',
      outputChannels: 2,
    })
    expect(await mockInvoke('measure_permission_status')).toEqual({
      status: 'authorized',
      authorized: true,
    })
    expect(await mockInvoke('measure_cancel')).toEqual({ cancelled: false })
  })

  it('needs the desktop app for a level check or a measurement', async () => {
    await expect(mockInvoke('measure_level_check', { request: {} })).rejects.toMatchObject({
      code: 'measure.desktop',
    })
    await expect(mockInvoke('measure_start', { request: {} })).rejects.toMatchObject({
      code: 'measure.desktop',
    })
  })
})

describe('live measurement wizard flow', () => {
  it('restores available channels and marks damaged recordings for re-measurement', async () => {
    const draft = createDraft()
    draft.points[0] = { ...draft.points[0], captured: true, channels: { left: true, right: true } }
    draft.points[1] = { ...draft.points[1], captured: true, channels: { left: true, right: true } }
    const saved = (point: SurveyPoint, channel: SurveyChannel) => ({
      ...captureFor(point, channel),
      handle: `${draft.id}/${point.id}/${channel}`,
    })
    const engine = createMockSurveyEngine({
      persist: false,
      initialDraft: draft,
      providers: {
        restore: async () => ({
          restored: [
            saved(draft.points[0], 'left'),
            saved(draft.points[0], 'right'),
            saved(draft.points[1], 'left'),
          ],
          failures: [
            { position: draft.points[1].id, channel: 'right', reason: 'checksum mismatch' },
          ],
        }),
      },
    })
    engine.resumeSurvey()
    await vi.waitFor(() => expect(engine.getState().busy).toBeNull())
    const [first, second] = engine.getState().draft.points
    expect(first.captured).toBe(true)
    expect(first.restored).toBe(true)
    expect(second.captured).toBe(false)
    expect(second.channels).toEqual({ left: true })
    expect(second.restoreError).toBe('checksum mismatch')
    const resumedDraft = engine.getState().draft
    engine.dispose()
    const resumed = createMockSurveyEngine({
      persist: false,
      initialDraft: resumedDraft,
      providers: {
        restore: async () => ({
          restored: [
            saved(draft.points[0], 'left'),
            saved(draft.points[0], 'right'),
            saved(draft.points[1], 'left'),
          ],
          failures: [],
        }),
      },
    })
    resumed.resumeSurvey()
    await vi.waitFor(() => expect(resumed.getState().busy).toBeNull())
    expect(resumed.getState().draft.points[1].restoreError).toBe('checksum mismatch')
    resumed.dispose()
  })

  it('loads devices and permission before Setup can continue', async () => {
    const providers: SurveyProviders = {
      listInputs: async () => DEVICES,
      permission: async () => ({ status: 'notDetermined', authorized: false }),
      defaultOutput: async () => ({ uid: 'test-output' }),
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    engine.startSurvey()
    await engine.loadDevices()
    const state = engine.getState()
    expect(state.inputs).toEqual(DEVICES)
    expect(state.draft.setup.inputUid).toBe('test-usb-mic')
    expect(state.draft.setup.outputUid).toBe('test-output')
    expect(state.permission).toBe('notDetermined')
    expect(canContinue(state)).toBe(false)
    expect(engine.getState().devicesBusy).toBe(false)
    engine.dispose()
  })

  it('reports no inputs honestly and leaves Setup open to a mic or a phone', async () => {
    const providers: SurveyProviders = {
      listInputs: async () => [],
      permission: async () => ({ status: 'authorized', authorized: true }),
      defaultOutput: async () => ({ uid: 'test-output', name: 'Speakers', outputChannels: 2 }),
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    engine.startSurvey()
    await engine.loadDevices()
    const state = engine.getState()
    expect(state.devicesError).toContain('No microphone inputs')
    expect(canContinue(state)).toBe(false)
    // "Check again" and "Refresh devices" wait while a check runs.
    expect(state.permissionBusy || state.devicesBusy).toBe(false)
    expect(state.draft.setup).toMatchObject({ outputUid: 'test-output', output: 'Speakers' })
    engine.setSetup({ micSource: 'phone' })
    expect(canContinue(engine.getState())).toBe(true)
    engine.dispose()
  })

  it('gates Level on the live check: too quiet fails, good passes', async () => {
    let mode: 'quiet' | 'good' = 'quiet'
    const providers: SurveyProviders = {
      levelCheck: async (_draft, onLevel) => {
        onLevel?.(-40)
        return mode === 'quiet' ? QUIET_LEVEL : GOOD_LEVEL
      },
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    engine.startSurvey()
    engine.next()
    engine.next()
    expect(engine.getState().stepIndex).toBe(STEP_INDEX.levels)
    await engine.checkLevel()
    let state = engine.getState()
    expect(state.level?.state).toBe('too-quiet')
    expect(state.busy).toBeNull()
    expect(canContinue(state)).toBe(false)
    mode = 'good'
    await engine.checkLevel()
    state = engine.getState()
    expect(state.level?.state).toBe('good')
    expect(canContinue(state)).toBe(true)
    engine.dispose()
  })

  it('goes on after a failed level test without the older reading', async () => {
    let fails = false
    const engine = createMockSurveyEngine({
      persist: false,
      providers: {
        levelCheck: async () => {
          if (fails) throw new Error('no stream')
          return QUIET_LEVEL
        },
      },
    })
    engine.startSurvey()
    engine.next()
    engine.next()
    await engine.checkLevel()
    fails = true
    await engine.checkLevel()
    expect(engine.getState().error).not.toBeNull()
    engine.setLevelState('good')
    expect(engine.getState()).toMatchObject({ level: null, error: null })
    expect(canContinue(engine.getState())).toBe(true)
    engine.dispose()
  })

  it('plays the test quieter after a fixed-gain mic clips, down to a floor', async () => {
    const levels: number[] = []
    const providers: SurveyProviders = {
      levelCheck: async (draft) => {
        levels.push(testLevelDbfs(draft))
        return { ...GOOD_LEVEL, state: 'clipping', clipping: '12 samples' }
      },
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    engine.startSurvey()
    for (let check = 0; check < 4; check += 1) await engine.checkLevel()
    // -20, then 6 dB quieter each time, never below -32 dBFS.
    expect(levels).toEqual([-20, -26, -32, -32])
    expect(engine.getState().draft.setup.testLevelDbfs).toBe(-32)
    // At the floor nothing is lowered, so the card asks to move the mic.
    expect(engine.getState().levelLowered).toBe(false)
    engine.dispose()
  })

  it('captures positions, keeps drift warnings and retries a position', async () => {
    const captured: string[] = []
    const providers: SurveyProviders = {
      capture: async (draft: SurveyDraft, point, channel) => {
        captured.push(`${point.id}:${channel}`)
        expect(draft.setup.inputUid).toBeTruthy()
        return {
          capture: captureFor(point, channel),
          summary: captureSummary(point, [
            {
              code: 'measure.no_drift_reference',
              message: 'Input and output use different clocks.',
            },
          ]),
        }
      },
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    baseState(engine)
    await engine.capturePoint()
    let state = engine.getState()
    expect(capturedPoints(state)).toHaveLength(1)
    expect(state.lastCapture?.accepted).toBe(true)
    expect(state.lastCapture?.warnings?.[0]?.code).toBe('measure.no_drift_reference')
    expect(state.lastCapture?.driftPpm).toBe(2.4)

    const first = state.draft.points[0]
    await engine.retryPoint(first.id)
    state = engine.getState()
    expect(capturedPoints(state)).toHaveLength(1)
    expect(captured).toEqual([
      `${first.id}:left`,
      `${first.id}:right`,
      `${first.id}:left`,
      `${first.id}:right`,
    ])
    expect(state.stepIndex).toBe(STEP_INDEX.measure)
    expect(state.error).toBeNull()
    engine.dispose()
  })

  it('analyses after each finished spot so the stop rule can settle', async () => {
    let analyses = 0
    const providers: SurveyProviders = {
      capture: async (_draft, point, channel) => ({
        capture: captureFor(point, channel),
        summary: captureSummary(point),
      }),
      analyze: async (draft, captures) => {
        analyses += 1
        const spots = new Set(captures.map((capture) => capture.pointId)).size
        return {
          analysis: {
            ...buildAnalysis(draft),
            room: { convergence: { spots, changeDb: 0.1, settled: spots >= 5, atCap: false } },
          } as unknown as AnalysisResult,
        }
      },
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    baseState(engine)
    for (let spot = 0; spot < 5; spot += 1) await engine.capturePoint()
    await vi.waitFor(() => expect(engine.getState().convergence?.spots).toBe(5))
    expect(analyses).toBe(4)
    expect(stopRule(engine.getState()).settled).toBe(true)
    engine.dispose()
  })

  it('captures left then right before marking a position complete', async () => {
    const channels: SurveyChannel[] = []
    const providers: SurveyProviders = {
      capture: async (_draft, point, channel) => {
        channels.push(channel)
        return {
          capture: captureFor(point, channel),
          summary: captureSummary(point),
        }
      },
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    baseState(engine)
    await engine.capturePoint()
    const state = engine.getState()
    expect(channels).toEqual(['left', 'right'])
    expect(capturedPoints(state)).toHaveLength(1)
    const point = state.draft.points[0]
    expect(point.captured).toBe(true)
    expect(point.channels).toEqual({ left: true, right: true })
    expect(state.lastCapture?.channel).toBe('right')
    expect(state.busy).toBeNull()
    engine.dispose()
  })

  it('keeps the left channel when the right sweep fails', async () => {
    const channels: SurveyChannel[] = []
    const providers: SurveyProviders = {
      capture: async (_draft, point, channel) => {
        channels.push(channel)
        if (channel === 'right') {
          throw new ApiError({ code: 'measure.no_signal', message: 'No sweep reached the mic.' })
        }
        return {
          capture: captureFor(point, channel),
          summary: captureSummary(point),
        }
      },
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    baseState(engine)
    await engine.capturePoint()
    const state = engine.getState()
    expect(channels).toEqual(['left', 'right'])
    const point = state.draft.points[0]
    expect(point.captured).toBe(false)
    expect(point.channels).toEqual({ left: true })
    expect(state.busy).toBeNull()
    expect(state.lastCapture?.accepted).toBe(false)
    engine.dispose()
  })

  it('retries a single channel without discarding the other', async () => {
    const calls: string[] = []
    const providers: SurveyProviders = {
      capture: async (_draft, point, channel) => {
        calls.push(channel)
        return {
          capture: captureFor(point, channel),
          summary: captureSummary(point),
        }
      },
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    baseState(engine)
    await engine.capturePoint()
    const point = engine.getState().draft.points[0]
    expect(calls).toEqual(['left', 'right'])
    await engine.retryPoint(point.id, 'right')
    expect(calls).toEqual(['left', 'right', 'right'])
    const state = engine.getState()
    expect(capturedPoints(state)).toHaveLength(1)
    expect(state.draft.points[0].channels).toEqual({ left: true, right: true })
    expect(state.lastCapture?.channel).toBe('right')
    engine.dispose()
  })

  it('uses one both-together sweep for mono/sub-only setups', async () => {
    const channels: SurveyChannel[] = []
    const providers: SurveyProviders = {
      capture: async (_draft, point, channel) => {
        channels.push(channel)
        return {
          capture: captureFor(point, channel),
          summary: captureSummary(point),
        }
      },
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    engine.startSurvey()
    engine.setSetup({ channelMode: 'both' })
    engine.next()
    engine.next()
    engine.setLevelState('good')
    engine.next()
    engine.next()
    await engine.capturePoint()
    expect(channels).toEqual(['both'])
    const state = engine.getState()
    expect(state.draft.points[0].captured).toBe(true)
    expect(state.draft.points[0].channels).toEqual({ both: true })
    engine.dispose()
  })

  it('keeps a cancelled measurement honest: nothing is stored', async () => {
    const providers: SurveyProviders = {
      capture: async () => {
        throw new ApiError({
          code: 'measure.cancelled',
          message: 'Measurement cancelled. The device was released and playback restored.',
        })
      },
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    baseState(engine)
    await engine.capturePoint()
    const state = engine.getState()
    expect(capturedPoints(state)).toHaveLength(0)
    expect(state.busy).toBeNull()
    expect(state.lastCapture?.accepted).toBe(false)
    expect(state.lastCapture?.cancelled).toBe(true)
    expect(state.error).toContain('Measurement cancelled')
    engine.dispose()
  })

  it('feeds captured IRs to the analysis provider', async () => {
    let analysed: SurveyCapture[] = []
    const providers: SurveyProviders = {
      capture: async (_draft, point, channel) => ({
        capture: captureFor(point, channel),
        summary: captureSummary(point),
      }),
      analyze: async (_draft, captures) => {
        analysed = captures
        return {
          analysis: {
            captured: captures.length,
            excluded: 0,
            active: captures.length,
            coverage: 0.8,
            uncertaintyHighDb: 1.1,
            rt60S: 0.32,
            modes: [],
            measuredLeft: [],
            measuredRight: [],
            average: [],
            target: [],
            overfitRisk: false,
          },
        }
      },
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    baseState(engine)
    for (let point = 0; point < 5; point += 1) await engine.capturePoint()
    engine.finishEarly()
    await engine.analyze()
    const state = engine.getState()
    expect(analysed).toHaveLength(10)
    expect(analysed[0].handle).toContain('survey-test/')
    expect(analysed[0].preview.length).toBeGreaterThan(0)
    expect(state.analysis?.captured).toBe(10)
    expect(state.busy).toBeNull()
    engine.dispose()
  })

  it('runs a live verification and accepts the measured result', async () => {
    const providers: SurveyProviders = {
      capture: async (_draft, point, channel) => ({
        capture: captureFor(point, channel),
        summary: captureSummary(point),
      }),
      analyze: async () => ({
        analysis: {
          captured: 3,
          excluded: 0,
          active: 3,
          coverage: 0.8,
          uncertaintyHighDb: 1.1,
          rt60S: 0.32,
          modes: [],
          measuredLeft: [],
          measuredRight: [],
          average: [],
          target: [],
          overfitRisk: false,
        },
      }),
      verify: async () => ({
        verification: {
          outcome: 'pass',
          comparedWith: 'uncorrected',
          rmsBeforeDb: 2.6,
          rmsAfterDb: 1.2,
          spatialBeforeDb: 1.4,
          spatialAfterDb: 1.1,
          rt60S: 0.32,
          clipping: 'none',
          note: 'Correction stayed on.',
          rows: [
            {
              label: 'RMS 100–300 Hz',
              before: '2.60 dB',
              after: '1.20 dB',
              state: 'pass',
            },
          ],
          curves: { before: [], after: [], target: [] },
        },
      }),
    }
    const engine = createMockSurveyEngine({ persist: false, providers })
    baseState(engine)
    for (let point = 0; point < 5; point += 1) await engine.capturePoint()
    engine.finishEarly()
    await engine.analyze()
    engine.next()
    engine.next()
    await engine.designCorrection()
    engine.next()
    expect(engine.getState().stepIndex).toBe(STEP_INDEX.listen)
    engine.next()
    await engine.saveAndVerify()
    const state = engine.getState()
    // Apply saves and verifies on the same step.
    expect(state.stepIndex).toBe(STEP_INDEX.apply)
    expect(state.verification?.outcome).toBe('pass')
    expect(state.verification?.curves).toBeDefined()
    expect(canContinue(state)).toBe(false)
    engine.acceptVerification()
    // All set shows on the Apply step until Done.
    expect(engine.getState().accepted).toBe(true)
    expect(engine.getState().status).toBe('active')
    engine.finish()
    expect(engine.getState().status).toBe('finished')
    engine.dispose()
  })
})
