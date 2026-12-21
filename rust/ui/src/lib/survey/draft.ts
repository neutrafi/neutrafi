import { isLiveMeasurementAvailable, type MeasureInputDevice } from '@/lib/measureApi'
import { DEFAULT_TARGET_VALUES } from '@/lib/target'
import { normalizeRoomTarget } from '@/lib/roomTargets'
import { DEFAULT_STRENGTH, STRENGTH_PRESETS, type StrengthPreset } from '@/lib/strength'
import type {
  CorrectionSettings,
  LevelReading,
  LevelState,
  SurveyArea,
  SurveyChannelMode,
  SurveyDraft,
  SurveyPoint,
  SurveySetup,
  SurveyStepId,
} from './types'

/** Fewest active spots the analysis and spot exclusion accept. */
export const MIN_POINTS = 3
/** Spots measured before "Stop here" is offered. */
export const MIN_SPOTS = 5
/** The survey offers no more spots after this many. */
export const MAX_SPOTS = 15

/** Browser-preview inputs before the preview backend answers `measure_list_inputs`. */
export const PREVIEW_INPUT_DEVICES: ReadonlyArray<MeasureInputDevice> = [
  {
    uid: 'mock-umik-1',
    name: 'UMIK-1',
    inputChannels: 1,
    outputChannels: 0,
    transport: 'usb',
    nominalSampleRate: 48_000,
    availableSampleRates: [44_100, 48_000, 96_000],
    isDefault: true,
  },
  {
    uid: 'mock-volt-2',
    name: 'Volt 2',
    inputChannels: 2,
    outputChannels: 2,
    transport: 'usb',
    nominalSampleRate: 48_000,
    availableSampleRates: [44_100, 48_000, 96_000],
    isDefault: false,
  },
  {
    uid: 'mock-built-in',
    name: 'Built-in microphone',
    inputChannels: 1,
    outputChannels: 0,
    transport: 'builtIn',
    nominalSampleRate: 48_000,
    availableSampleRates: [48_000],
    isDefault: false,
  },
]

function defaultBands(levelDb: number, noiseFloorDb: number) {
  return {
    full: { rmsDbfs: levelDb, peakDbfs: levelDb + 5.3, noiseFloorDbfs: noiseFloorDb },
    low: { rmsDbfs: levelDb - 1.6, peakDbfs: levelDb + 3.2, noiseFloorDbfs: noiseFloorDb + 6 },
    mid: { rmsDbfs: levelDb - 2.7, peakDbfs: levelDb + 2.6, noiseFloorDbfs: noiseFloorDb - 2 },
    high: { rmsDbfs: levelDb - 5.4, peakDbfs: levelDb + 0.1, noiseFloorDbfs: noiseFloorDb - 6 },
  }
}

export const LEVEL_READINGS: Record<LevelState, LevelReading> = {
  'too-quiet': {
    state: 'too-quiet',
    levelDb: -51.4,
    noiseFloorDb: -68,
    snrDb: 16.6,
    bands: defaultBands(-51.4, -68),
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
    bands: defaultBands(-18.2, -64),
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
    bands: defaultBands(0.4, -62),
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
    bands: defaultBands(-21.4, -38),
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

/** Spot layouts in room metres; the seat is always first. */
const SPOT_LAYOUTS: Record<SurveyArea, ReadonlyArray<[number, number, string]>> = {
  // Seat cluster: every spot within 40 cm of the seat.
  seat: [
    [3.0, 2.76, 'Seat'],
    [2.6, 2.76, '40 cm left'],
    [3.4, 2.76, '40 cm right'],
    [3.0, 2.46, '30 cm forward'],
    [3.0, 3.06, '30 cm back'],
    [2.7, 2.46, 'Front left'],
    [3.3, 2.46, 'Front right'],
    [2.7, 3.06, 'Back left'],
    [3.3, 3.06, 'Back right'],
    [2.8, 2.76, '20 cm left'],
    [3.2, 2.76, '20 cm right'],
    [3.0, 2.61, '15 cm forward'],
    [3.0, 2.91, '15 cm back'],
    [3.0, 2.36, '40 cm forward'],
    [3.0, 3.16, '40 cm back'],
  ],
  sofa: [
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
  ],
}

export function makePoints(area: SurveyArea): SurveyPoint[] {
  return SPOT_LAYOUTS[area].slice(0, MAX_SPOTS).map(([x, y, note], index) => ({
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

/** The correction limits a strength preset sets; Advanced can still edit them. */
export function strengthCorrection(
  strength: StrengthPreset,
): Pick<CorrectionSettings, 'strength' | 'boostLfDb' | 'boostHfDb' | 'cutDb' | 'amount'> {
  const preset = STRENGTH_PRESETS[strength]
  return {
    strength,
    boostLfDb: preset.maxBoostDb,
    boostHfDb: preset.maxBoostDb,
    cutDb: -preset.maxCutDb,
    amount: Math.round(preset.amount * 100),
  }
}

export function createDraft(overrides: Partial<SurveyDraft> = {}): SurveyDraft {
  const now = Date.now()
  const live = isLiveMeasurementAvailable()
  return {
    version: 2,
    id: makeId(),
    startedAt: now,
    updatedAt: now,
    name: 'Studio room',
    seat: 'Main seat',
    area: 'seat',
    micId: 'native',
    orientation: 0,
    setup: live
      ? {
          input: '',
          output: '',
          inputUid: '',
          outputUid: '',
          outputChannels: 0,
          outputPair: 0,
          sampleRate: 0,
          inputChannels: 0,
          channelMode: 'stereo',
          timing: 'loopback',
          timingTested: false,
          timingMessage: '',
        }
      : {
          input: PREVIEW_INPUT_DEVICES[0].name,
          output: 'System output',
          inputUid: PREVIEW_INPUT_DEVICES[0].uid,
          outputUid: 'mock-system-output',
          outputChannels: 2,
          outputPair: 0,
          sampleRate: PREVIEW_INPUT_DEVICES[0].nominalSampleRate,
          inputChannels: PREVIEW_INPUT_DEVICES[0].inputChannels,
          channelMode: 'stereo',
          timing: 'loopback',
          timingTested: true,
          timingMessage: 'Reference heard on both channels · 3.1 ms',
        },
    anchors: ['left', 'right'],
    points: makePoints('seat'),
    finishedEarly: false,
    targetPreset: 'preference',
    targetValues: { ...DEFAULT_TARGET_VALUES },
    roomTarget: normalizeRoomTarget(),
    correction: {
      ...strengthCorrection(DEFAULT_STRENGTH),
      latency: 'minimum',
      matchLevel: false,
      alignArrival: null,
      rangeHz: null,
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
function normalizeMicId(micId: string | undefined): string {
  return micId === 'imported' || micId === 'native' ? micId : 'native'
}

function isMockUid(uid: unknown): boolean {
  return typeof uid === 'string' && uid.startsWith('mock-')
}

/** Stored drafts from the browser mock must not bring the fake mic or timing back. */
function stripStoredMocks(setup: SurveySetup): SurveySetup {
  // Browser preview and tests keep their mock devices; only the desktop app strips them.
  if (!isLiveMeasurementAvailable()) return setup
  const inputMock = isMockUid(setup.inputUid)
  const outputMock = isMockUid(setup.outputUid)
  if (!inputMock && !outputMock) return setup
  return {
    ...setup,
    ...(inputMock
      ? {
          input: '',
          inputUid: '',
          sampleRate: 0,
          inputChannels: 0,
          timingTested: false,
          timingMessage: '',
        }
      : {}),
    ...(outputMock ? { output: '', outputUid: '', outputChannels: 0, outputPair: 0 } : {}),
  }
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
    area: draft.area === 'sofa' ? 'sofa' : 'seat',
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
    // Drafts saved before the target library aim for Living-room warm.
    roomTarget: normalizeRoomTarget(draft.roomTarget),
    correction: { ...base.correction, ...(draft.correction ?? {}) },
    seatAnchor: validSeatAnchor(draft.seatAnchor),
  }
}

/** Where each version-1 step continues in the version-2 survey. */
const V1_STEPS: Record<string, SurveyStepId> = {
  setup: 'setup',
  mic: 'setup',
  level: 'levels',
  anchors: 'speakers',
  points: 'area',
  measure: 'measure',
  analyze: 'results',
  target: 'target',
  design: 'strength',
  apply: 'apply',
  verify: 'apply',
}

/**
 * Bring a stored draft to version 2, or return null when it cannot resume.
 * Version-1 spots keep their ids, so their recordings restore as before; they
 * used the wide layout, which is the sofa area now.
 */
export function migrateDraft(raw: unknown): SurveyDraft | null {
  if (!raw || typeof raw !== 'object') return null
  const stored = raw as Record<string, unknown>
  if (typeof stored.id !== 'string' || !Array.isArray(stored.points)) return null
  if (stored.version === 2)
    return {
      ...(stored as unknown as SurveyDraft),
      setup: stripStoredMocks((stored as unknown as SurveyDraft).setup),
      micId: normalizeMicId(stored.micId as string),
    }
  if (stored.version !== 1) return null
  let step: SurveyStepId | undefined
  if (stored.step !== undefined) {
    step =
      typeof stored.step === 'string' && Object.hasOwn(V1_STEPS, stored.step)
        ? V1_STEPS[stored.step]
        : undefined
    if (!step) return null
  }
  // Quick/Detailed and the point budget are gone; the area replaces them.
  const rest = { ...stored }
  delete rest.budget
  delete rest.flow
  const correction = (stored.correction ?? {}) as Partial<CorrectionSettings>
  return {
    ...(rest as unknown as SurveyDraft),
    version: 2,
    area: 'sofa',
    step,
    micId: normalizeMicId(stored.micId as string),
    setup: stripStoredMocks((rest as unknown as SurveyDraft).setup),
    correction: { strength: DEFAULT_STRENGTH, ...correction } as CorrectionSettings,
  }
}

/** Channels that must be captured at every position for the current setup. */

/** A stored seat anchor, or null when it is missing or not two finite numbers. */
function validSeatAnchor(anchor: unknown): { xM: number; yM: number } | null {
  if (typeof anchor !== 'object' || anchor === null) return null
  const { xM, yM } = anchor as { xM?: unknown; yM?: unknown }
  return typeof xM === 'number' &&
    Number.isFinite(xM) &&
    typeof yM === 'number' &&
    Number.isFinite(yM)
    ? { xM, yM }
    : null
}
