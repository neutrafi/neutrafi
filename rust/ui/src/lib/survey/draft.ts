import { MOCK_INPUT_DEVICES } from '@/lib/measureApi'
import { DEFAULT_TARGET_VALUES } from '@/lib/target'
import { BUDGET_BY_ID } from './types'
import type {
  LevelReading,
  LevelState,
  SurveyBudgetId,
  SurveyChannelMode,
  SurveyDraft,
  SurveyPoint,
  SurveySetup,
} from './types'

export const MIN_POINTS = 3

export const LEVEL_READINGS: Record<LevelState, LevelReading> = {
  'too-quiet': {
    state: 'too-quiet',
    levelDb: -51.4,
    noiseFloorDb: -68,
    snrDb: 16.6,
    clipping: 'none',
    driftMs: 0.4,
    title: 'The mic hears almost nothing.',
    fix: 'Raise the interface gain or choose another input.',
  },
  good: {
    state: 'good',
    levelDb: -18.2,
    noiseFloorDb: -64,
    snrDb: 46,
    clipping: 'none',
    driftMs: 0.3,
    title: 'Room is quiet enough.',
    fix: 'Keep the mic where the seat is.',
  },
  clipping: {
    state: 'clipping',
    levelDb: 0.4,
    noiseFloorDb: -62,
    snrDb: 62.4,
    clipping: '12 samples',
    driftMs: 0.4,
    title: 'The input is clipping.',
    fix: 'Lower the gain by 6 dB.',
  },
  noisy: {
    state: 'noisy',
    levelDb: -21.4,
    noiseFloorDb: -38,
    snrDb: 16.6,
    clipping: 'none',
    driftMs: 0.5,
    title: 'Noise is too high below 120 Hz.',
    fix: 'Pause HVAC or close the window.',
  },
}

export function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value))
}

function makeId(): string {
  return `survey-${Date.now().toString(36)}`
}

export function makePoints(budget: SurveyBudgetId): SurveyPoint[] {
  const positions: Array<[number, number, string]> = [
    [3.0, 2.76, 'Seat centre'],
    [2.05, 2.52, 'Left of seat'],
    [3.92, 2.58, 'Right of seat'],
    [2.32, 2.16, 'Front left'],
    [3.62, 2.1, 'Front right'],
    [2.2, 3.4, 'Back left'],
    [3.8, 3.42, 'Back right'],
    [3.0, 1.72, 'Front centre'],
    [3.0, 3.5, 'Back centre'],
    [1.55, 2.95, 'Far left'],
    [4.5, 2.98, 'Far right'],
    [2.4, 1.35, 'Front far left'],
    [3.6, 1.35, 'Front far right'],
    [2.4, 3.9, 'Rear far left'],
    [3.6, 3.9, 'Rear far right'],
  ]
  const count = BUDGET_BY_ID[budget].points
  return positions.slice(0, count).map(([x, y, note], index) => ({
    id: `p${index}`,
    label: String(index + 1),
    x,
    y,
    captured: false,
    skipped: false,
    active: true,
    channels: {},
    note,
  }))
}

export function createDraft(overrides: Partial<SurveyDraft> = {}): SurveyDraft {
  const now = Date.now()
  return {
    version: 1,
    id: makeId(),
    startedAt: now,
    updatedAt: now,
    name: 'Studio room',
    seat: 'Main seat',
    budget: 'standard',
    flow: 'detailed',
    micId: 'native',
    orientation: 0,
    setup: {
      input: MOCK_INPUT_DEVICES[0].name,
      output: 'System output',
      inputUid: MOCK_INPUT_DEVICES[0].uid,
      outputUid: 'mock-system-output',
      outputChannels: 2,
      outputPair: 0,
      sampleRate: MOCK_INPUT_DEVICES[0].nominalSampleRate,
      inputChannels: MOCK_INPUT_DEVICES[0].inputChannels,
      channelMode: 'stereo',
      timing: 'loopback',
      timingTested: true,
      timingMessage: 'Reference heard on both channels · 3.1 ms',
    },
    anchors: ['left', 'right'],
    points: makePoints('standard'),
    finishedEarly: false,
    targetPreset: 'preference',
    targetValues: { ...DEFAULT_TARGET_VALUES },
    correction: {
      boostLfDb: 6,
      boostHfDb: 3,
      cutDb: -12,
      amount: 100,
      latency: 'minimum',
      matchLevel: false,
      alignArrival: null,
    },
    ...overrides,
  }
}

/**
 * A draft with captured sample points and the demo name. The Tauri adapter
 * uses it to drive the offline simulate -> analysis -> design pipeline.
 */
export function createDemoDraft(base: SurveyDraft = createDraft()): SurveyDraft {
  const points = base.points.map((point, index) => ({
    ...point,
    captured: index < Math.min(5, base.points.length),
    skipped: false,
    active: true,
  }))
  return {
    ...base,
    name: 'Demo room (simulated)',
    points,
    finishedEarly: false,
    setup: { ...base.setup, timingTested: true },
  }
}

/** The demo mic ids are gone; only a real import or the flat default remains. */
export function normalizeMicId(micId: string | undefined): string {
  return micId === 'imported' || micId === 'native' ? micId : 'native'
}

/** Fill fields added after a draft was saved, so resume never blocks on `undefined`. */
export function normalizeDraft(draft: SurveyDraft): SurveyDraft {
  const base = createDraft()
  const savedSetup = (draft.setup ?? {}) as Partial<SurveySetup> & {
    channel?: 'L' | 'R' | 'stereo' | 'both'
  }
  const channelMode: SurveyChannelMode =
    savedSetup.channelMode === 'both' || savedSetup.channel === 'both' ? 'both' : 'stereo'
  return {
    ...base,
    ...draft,
    micId: normalizeMicId(draft.micId),
    flow: draft.flow === 'quick' ? 'quick' : 'detailed',
    setup: {
      ...base.setup,
      ...savedSetup,
      inputUid: draft.setup?.inputUid ?? base.setup.inputUid,
      outputUid: draft.setup?.outputUid ?? base.setup.outputUid,
      sampleRate: draft.setup?.sampleRate ?? base.setup.sampleRate,
      inputChannels: draft.setup?.inputChannels ?? base.setup.inputChannels,
      outputChannels: draft.setup?.outputChannels ?? base.setup.outputChannels,
      outputPair: draft.setup?.outputPair ?? 0,
      channelMode,
    },
    points: (draft.points?.length ? draft.points : base.points).map((point) => ({
      ...point,
      channels: { ...(point.channels ?? {}) },
    })),
    targetValues: { ...base.targetValues, ...(draft.targetValues ?? {}) },
    correction: { ...base.correction, ...(draft.correction ?? {}) },
  }
}

/** Channels that must be captured at every position for the current setup. */
