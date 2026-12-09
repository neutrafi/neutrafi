import { MOCK_INPUT_DEVICES, isLiveMeasurementAvailable } from '@/lib/measureApi'
import { BUDGET_BY_ID, SURVEY_STEPS } from './types'
import type { SurveyChannel, SurveyDraft, SurveyPoint, SurveyState } from './types'
import { LEVEL_READINGS, MIN_POINTS, clamp, createDraft, normalizeDraft } from './draft'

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

export function budgetProgress(state: SurveyState): {
  captured: number
  budget: number
  percent: number
} {
  const captured = capturedPoints(state).length
  const budget = BUDGET_BY_ID[state.draft.budget].points
  return { captured, budget, percent: clamp((captured / budget) * 100, 0, 100) }
}

export function continueHint(state: SurveyState): string | null {
  if (state.busy) return 'Working…'
  switch (currentStep(state).id) {
    case 'setup': {
      const phone = state.draft.setup.micSource === 'phone'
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
    case 'mic':
      if (!state.draft.setup.inputUid) return 'Choose a microphone input.'
      return state.draft.micId || state.draft.importedMic ? null : 'Choose a microphone file.'
    case 'level':
      return state.level.state === 'good' ? null : 'Get a good level before continuing.'
    case 'anchors':
      return state.draft.anchors.length >= 2 ? null : 'At least two reference points are needed.'
    case 'points':
      return null
    case 'measure':
      return capturedPoints(state).length >= MIN_POINTS ? null : 'At least 3 points are needed.'
    case 'analyze':
      return state.analysis && activePoints(state).length >= MIN_POINTS
        ? null
        : 'Add at least 3 active points to analyse.'
    case 'target':
      return null
    case 'design':
      return state.design ? null : 'Design the correction first.'
    case 'apply':
      return state.savedProfile ? null : 'Save the profile first.'
    case 'verify':
      return state.verification ? null : 'Run verification first.'
    default:
      return null
  }
}

export function canContinue(state: SurveyState): boolean {
  return continueHint(state) === null && state.stepIndex < SURVEY_STEPS.length - 1
}

export function canGoToStep(state: SurveyState, index: number): boolean {
  return index >= 0 && index <= state.stepIndex && index < SURVEY_STEPS.length
}

export function isPointsComplete(state: SurveyState): boolean {
  const { captured, budget } = budgetProgress(state)
  return captured >= budget
}

/** Frequencies used by every mock response chart. */
