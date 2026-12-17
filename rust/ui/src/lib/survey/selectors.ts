import { afterTest, micGainKind, micSensitivityDb, seatSplDb } from '@/lib/levelPrompts'
import { loadMicLibrary } from '@/lib/micLibrary'
import {
  MOCK_INPUT_DEVICES,
  ROOM_MEASUREMENT_UNAVAILABLE,
  isLiveMeasurementAvailable,
} from '@/lib/measureApi'
import type { RoomAnalysis } from '@/lib/roomApi'
import { SURVEY_STEPS } from './types'
import type { SurveyChannel, SurveyDraft, SurveyPoint, SurveyState } from './types'
import {
  LEVEL_READINGS,
  MAX_SPOTS,
  MIN_POINTS,
  MIN_SPOTS,
  clamp,
  createDraft,
  normalizeDraft,
} from './draft'

export function requiredChannels(state: SurveyState): SurveyChannel[] {
  return state.draft.setup.channelMode === 'both' ? ['both'] : ['left', 'right']
}

/** Human label for a capture channel. */
export function channelLabel(channel: SurveyChannel): string {
  switch (channel) {
    case 'left':
      return 'L'
    case 'right':
      return 'R'
    default:
      return 'Summed'
  }
}

/** Whether one position has accepted one channel. */
export function pointChannelDone(point: SurveyPoint, channel: SurveyChannel): boolean {
  if (point.channels?.[channel] === true) return true
  return channel === 'both' && point.captured
}

/** Whether every required channel is accepted at one position. */
export function pointChannelsComplete(state: SurveyState, point: SurveyPoint): boolean {
  return requiredChannels(state).every((channel) => pointChannelDone(point, channel))
}

/** Channel checklist for one position, in capture order. */
export function pointChannelState(
  state: SurveyState,
  point: SurveyPoint,
): Array<{ channel: SurveyChannel; done: boolean }> {
  return requiredChannels(state).map((channel) => ({
    channel,
    done: pointChannelDone(point, channel),
  }))
}

export function createInitialState(draft: SurveyDraft = createDraft()): SurveyState {
  draft = normalizeDraft(draft)
  return {
    status: 'idle',
    stepIndex: 0,
    busy: null,
    progress: 0,
    level: LEVEL_READINGS.good,
    phone: 'closed',
    phoneCode: '482 917',
    draft,
    analysis: null,
    design: null,
    verification: null,
    verificationOutcome: 'pass',
    savedProfile: null,
    lastCapture: null,
    error: null,
    // The browser preview starts usable; the desktop shell waits for the real
    // TCC status and Core Audio device list before Setup can continue.
    permission: isLiveMeasurementAvailable() ? 'unknown' : 'authorized',
    permissionBusy: false,
    inputs: isLiveMeasurementAvailable() ? [] : MOCK_INPUT_DEVICES.map((device) => ({ ...device })),
    devicesBusy: false,
    devicesError: null,
    levelLive: null,
  }
}

/** True for the simulated demo room, which has no real seat to verify. */
export function isDemoSurvey(state: SurveyState): boolean {
  return state.demo === true || state.draft.name === 'Demo room (simulated)'
}

export function capturedPoints(state: SurveyState): SurveyPoint[] {
  return state.draft.points.filter((point) => point.captured)
}

export function activePoints(state: SurveyState): SurveyPoint[] {
  return state.draft.points.filter((point) => point.captured && point.active)
}

export function currentStep(state: SurveyState): (typeof SURVEY_STEPS)[number] {
  return SURVEY_STEPS[clamp(state.stepIndex, 0, SURVEY_STEPS.length - 1)]
}

export function suggestedPoint(state: SurveyState): SurveyPoint | null {
  return state.draft.points.find((point) => !point.captured && !point.skipped) ?? null
}

export function suggestionCopy(state: SurveyState): { title: string; reason: string } {
  const captured = capturedPoints(state).length
  const next = suggestedPoint(state)
  if (!next) {
    return {
      title: 'Coverage is enough',
      reason: 'Every suggested point is captured. Analyse the field model.',
    }
  }
  if (captured === 0) {
    return {
      title: 'Start at the seat.',
      reason: 'The first point is the reference and cannot be skipped.',
    }
  }
  return {
    title: `Move to ${next.note ?? `point ${next.label}`}.`,
    reason:
      captured < 4
        ? 'Least certain area · ±2.9 dB at 80–160 Hz'
        : 'Tightens 40–120 Hz without adding points elsewhere.',
  }
}

/** Captured spots against the planned layout. */
export function spotProgress(state: SurveyState): {
  captured: number
  planned: number
  percent: number
} {
  const captured = capturedPoints(state).length
  const planned = Math.min(MAX_SPOTS, state.draft.points.length)
  return { captured, planned, percent: clamp((captured / planned) * 100, 0, 100) }
}

/**
 * When the measure step offers to stop. It only decides when Continue is
 * offered; positions never weight or select captures.
 */
export function stopRule(state: SurveyState): {
  captured: number
  /** "Stop here" is allowed. */
  canStop: boolean
  /** The analysis reports that the average has settled. */
  settled: boolean
  /** No more spots are offered. */
  atCap: boolean
} {
  const captured = capturedPoints(state).length
  const room = state.analysis?.room as RoomAnalysis | undefined
  const convergence = state.convergence ?? room?.convergence ?? null
  const canStop = captured >= MIN_SPOTS
  return {
    captured,
    canStop,
    settled: canStop && convergence?.settled === true,
    atCap:
      captured >= MAX_SPOTS ||
      convergence?.atCap === true ||
      (captured > 0 && suggestedPoint(state) === null),
  }
}

export function continueHint(state: SurveyState, measurementAvailable = true): string | null {
  if (state.busy) return 'Working…'
  switch (currentStep(state).id) {
    case 'setup':
      return setupHint(state, measurementAvailable) ?? micHint(state)
    case 'levels': {
      // Continue once the level is accepted: a good result, or the user kept
      // going on a noisy room, which marks the reading with the canned good
      // one. A loud seat (over 85 dB SPL) is not accepted until a re-test
      // comes back comfortable.
      const splDb = seatSplDb(state.level, micSensitivityDb(state.draft, loadMicLibrary()))
      const accepted =
        state.level === LEVEL_READINGS.good ||
        afterTest(state.level, micGainKind(state.draft, state.inputs), splDb) === 'good'
      return accepted ? null : 'Get a good level before continuing.'
    }
    case 'speakers':
      // The grille check confirms speakers into the draft; the phone flow
      // waits for both of them. The manual check keeps the reference-point rule.
      return state.draft.anchors.length >= 2
        ? null
        : state.draft.setup.micSource === 'phone' && state.phone === 'paired'
          ? 'Waiting for both speakers.'
          : 'At least two reference points are needed.'
    case 'area':
      return null
    case 'measure':
      return capturedPoints(state).length >= MIN_SPOTS
        ? null
        : `Measure at least ${MIN_SPOTS} spots.`
    case 'results':
      return state.analysis && activePoints(state).length >= MIN_POINTS
        ? null
        : `Add at least ${MIN_POINTS} active spots to analyse.`
    case 'target':
      return null
    case 'strength':
      return state.design ? null : 'Design the correction first.'
    case 'listen':
      return null
    case 'apply':
      if (state.accepted) return null
      if (!state.savedProfile) return 'Save the profile first.'
      return state.verification ? null : 'Run verification first.'
    default:
      return null
  }
}

function setupHint(state: SurveyState, measurementAvailable: boolean): string | null {
  const phone = state.draft.setup.micSource === 'phone'
  if (!measurementAvailable) return ROOM_MEASUREMENT_UNAVAILABLE
  if (!phone) {
    if (state.permissionBusy || state.devicesBusy) return 'Checking the audio devices…'
    if (state.permission !== 'authorized') {
      return 'Allow microphone access before continuing.'
    }
    if (state.devicesError) return state.devicesError
  }
  if (!state.draft.name.trim()) return 'Name the profile before continuing.'
  if (!phone && !state.draft.setup.inputUid) return 'Choose a microphone input.'
  if (!state.draft.setup.outputUid) return 'Choose a playback output.'
  if ((state.draft.setup.outputChannels ?? 0) < 2)
    return 'Choose an output with at least two channels.'
  if (
    !Number.isInteger(state.draft.setup.outputPair ?? 0) ||
    (state.draft.setup.outputPair ?? 0) < 0 ||
    (state.draft.setup.outputPair ?? 0) % 2 !== 0 ||
    (state.draft.setup.outputPair ?? 0) + 1 >= (state.draft.setup.outputChannels ?? 0)
  )
    return 'Choose a valid output channel pair.'
  if (!phone && !state.draft.setup.timingTested) return 'Test the timing reference first.'
  return null
}

/** The microphone panel only shows for a mic on this computer. */
function micHint(state: SurveyState): string | null {
  if (state.draft.setup.micSource === 'phone') return null
  return state.draft.micId || state.draft.importedMic ? null : 'Choose a microphone file.'
}

export function canContinue(state: SurveyState): boolean {
  return continueHint(state) === null && state.stepIndex < SURVEY_STEPS.length - 1
}

export function canGoToStep(state: SurveyState, index: number): boolean {
  return index >= 0 && index <= state.stepIndex && index < SURVEY_STEPS.length
}

/** Frequencies used by every mock response chart. */
