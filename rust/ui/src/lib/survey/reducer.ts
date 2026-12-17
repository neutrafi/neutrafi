import type { MeasureInputDevice } from '@/lib/measureApi'
import type { SavedRoomTarget } from '@/lib/roomTargets'
import { presetById } from '@/lib/target'
import type { TargetPresetId, TargetValues } from '@/lib/target'
import { normalizeRoomTarget } from '@/lib/roomTargets'
import type { RoomTarget } from '@/types'
import { SURVEY_STEPS } from './types'
import type {
  BlindTestProgress,
  AnalysisResult,
  CaptureProblem,
  CaptureSummary,
  CorrectionDesign,
  CorrectionSettings,
  ImportedMicInfo,
  LevelReading,
  LevelState,
  PermissionState,
  SavedRoomProfile,
  SurveyArea,
  SurveyBusy,
  SurveyCapture,
  SurveyChannel,
  SurveyDraft,
  SurveySetup,
  SurveyState,
  VerificationOutcome,
  VerificationResult,
} from './types'
import { STEP_INDEX, nextStepIndex, previousStepIndex, resumeStepIndex } from './flow'
import { LEVEL_READINGS, MIN_POINTS, MIN_SPOTS, clamp, createDraft, makePoints } from './draft'
import {
  activePoints,
  canContinue,
  canGoToStep,
  capturedPoints,
  channelLabel,
  createInitialState,
  currentStep,
  pointChannelDone,
  requiredChannels,
  suggestedPoint,
} from './selectors'
import { buildAnalysis, buildDesign, buildVerification } from './curves'

export function cloneDraft(draft: SurveyDraft): SurveyDraft {
  return {
    ...draft,
    setup: { ...draft.setup },
    anchors: [...draft.anchors],
    points: draft.points.map((point) => ({ ...point })),
    targetValues: { ...draft.targetValues },
    roomTarget: { ...draft.roomTarget, fineTune: { ...draft.roomTarget.fineTune } },
    correction: { ...draft.correction },
  }
}

function makeProfile(state: SurveyState): SavedRoomProfile {
  const active = activePoints(state).length
  return {
    version: 1,
    name: state.draft.name.trim() || 'Studio room',
    points: capturedPoints(state).length,
    activePoints: active,
    verifiedAt: Date.now(),
    rmsDb: state.verification?.rmsAfterDb ?? 1.4,
    rt60S: state.analysis?.rt60S ?? 0.31,
    safetyGainDb: state.design?.safetyGainDb ?? -4.5,
    latencyMs: state.design?.latencyMs ?? 2.1,
    stale: false,
  }
}

/** Attach the design's before / target / after curves when the design has them. */
function withCurves(profile: SavedRoomProfile, design: CorrectionDesign | null): SavedRoomProfile {
  if (!design || design.before.length === 0 || design.after.length === 0) return profile
  return {
    ...profile,
    curves: { before: design.before, target: design.target, after: design.after },
  }
}

export type SurveyAction =
  | { type: 'start' }
  | { type: 'resume'; draft?: SurveyDraft | null }
  | {
      type: 'refine'
      draft: SurveyDraft
      profileId: string
      seatAnchor?: SurveyState['seatAnchor']
    }
  | {
      type: 'restored'
      captures: SurveyCapture[]
      failures: Array<{ position: string; channel: string; reason: string }>
    }
  | { type: 'exit'; keepDraft: boolean }
  | { type: 'goto'; index: number }
  | { type: 'next' }
  | { type: 'back' }
  | { type: 'setArea'; area: SurveyArea }
  | { type: 'setSetup'; patch: Partial<SurveySetup> & { name?: string; seat?: string } }
  | { type: 'swapOutputChannels' }
  | { type: 'setMic'; micId: string; orientation: 0 | 30 | 90 }
  | { type: 'setLevel'; level: LevelState }
  | { type: 'levelReading'; reading: LevelReading }
  | { type: 'lowerTestLevel'; levelDbfs: number }
  | { type: 'levelDone' }
  | { type: 'liveLevel'; levelDb: number | null }
  | { type: 'devicesLoading' }
  | {
      type: 'devicesLoaded'
      devices: MeasureInputDevice[]
      outputUid?: string | null
      outputChannels?: number
      permission?: PermissionState | null
    }
  | { type: 'devicesFailed'; message: string }
  | { type: 'permissionBusy' }
  | { type: 'permissionLoaded'; status: PermissionState }
  | { type: 'micImported'; mic: ImportedMicInfo }
  | { type: 'uncapturePoint'; id: string; channel?: SurveyChannel }
  | { type: 'toggleAnchor'; id: string }
  | { type: 'testChirps' }
  | { type: 'beginCapture' }
  | { type: 'captureProgress'; progress: number }
  | { type: 'captureDone'; summary?: CaptureSummary; pointId?: string }
  | {
      type: 'captureChannelDone'
      channel: SurveyChannel
      summary?: CaptureSummary
      pointId?: string
    }
  | { type: 'captureSettled'; summary?: CaptureSummary }
  | {
      type: 'captureFailed'
      message: string
      cancelled?: boolean
      channel?: SurveyChannel
      pointId?: string
      code?: string
    }
  | { type: 'rejectCapture'; id: string; reason: CaptureProblem }
  | { type: 'seatAnchor'; anchor: SurveyState['seatAnchor'] }
  | { type: 'pause' }
  | { type: 'finishEarly' }
  | { type: 'skipPoint'; id: string }
  | { type: 'togglePoint'; id: string }
  | { type: 'addPoints' }
  | { type: 'analysisProgress'; progress: number }
  | { type: 'analysisDone'; analysis?: AnalysisResult }
  | { type: 'convergence'; convergence: SurveyState['convergence'] }
  | { type: 'setTargetPreset'; preset: TargetPresetId }
  | { type: 'setTargetValues'; values: TargetValues }
  | { type: 'setRoomTarget'; target: RoomTarget; customName?: string }
  | { type: 'savedTargets'; list: SavedRoomTarget[] }
  | { type: 'setCompareTarget'; choice: string }
  | { type: 'setCorrection'; patch: Partial<CorrectionSettings> }
  | { type: 'designProgress'; progress: number }
  | { type: 'designDone'; design?: CorrectionDesign }
  | { type: 'saveProfile'; saved?: SavedRoomProfile }
  | {
      type: 'demoLoaded'
      draft: SurveyDraft
      analysis: AnalysisResult
      design: CorrectionDesign | null
    }
  | { type: 'verifyProgress'; progress: number }
  | { type: 'verifyDone' }
  | { type: 'verificationMeasured'; verification: VerificationResult }
  | { type: 'setVerificationOutcome'; outcome: VerificationOutcome }
  | { type: 'acceptVerification' }
  | { type: 'skipVerification' }
  | { type: 'finishSurvey' }
  | { type: 'blindTest'; progress: BlindTestProgress | null }
  | { type: 'phoneOpen' }
  | { type: 'phonePaired' }
  | { type: 'phoneFailed' }
  | { type: 'phoneClose' }
  | { type: 'busy'; busy: SurveyBusy; progress?: number }
  | { type: 'error'; message: string }
  | { type: 'dismissError' }

/** A spot left the average: drop the settle measure until the analysis runs again. */
function staleConvergence(
  state: SurveyState,
  points: SurveyDraft['points'],
): Pick<SurveyState, 'convergence' | 'convergenceHistory'> {
  const spots = points.filter((point) => point.captured).length
  return {
    convergence: null,
    convergenceHistory: (state.convergenceHistory ?? []).filter((entry) => entry.spots <= spots),
  }
}

/** Shown when a refine opens on another output than the one it measured. */
export const REFINE_OUTPUT_CHANGED =
  'The output changed since this measurement. Check the setup and find your speakers again. Your spots are kept.'

function withDraft(state: SurveyState, draft: SurveyDraft): SurveyState {
  return { ...state, draft: { ...draft, updatedAt: Date.now() } }
}

function jumpTo(state: SurveyState, index: number): SurveyState {
  const nextIndex = clamp(index, 0, SURVEY_STEPS.length - 1)
  return {
    ...state,
    draft: { ...state.draft, step: SURVEY_STEPS[nextIndex].id },
    stepIndex: nextIndex,
    busy: null,
    progress: 0,
    error: null,
    ...(nextIndex > STEP_INDEX.measure
      ? { lastCapture: state.lastCapture }
      : { lastCapture: null }),
  }
}

export function normalizePermission(status: string): PermissionState {
  switch (status) {
    case 'authorized':
    case 'denied':
    case 'restricted':
    case 'notDetermined':
    case 'unknown':
      return status
    default:
      return 'unknown'
  }
}

function summaryFor(
  state: SurveyState,
  pointId: string,
  channel: SurveyChannel = 'left',
): CaptureSummary {
  const captured = state.draft.points.filter(
    (point) => point.captured || point.id === pointId,
  ).length
  return {
    pointId,
    channel,
    accepted: true,
    message: `Point ${captured} ${channelLabel(channel)} accepted`,
  }
}

export function surveyReducer(state: SurveyState, action: SurveyAction): SurveyState {
  switch (action.type) {
    case 'start':
      return {
        ...createInitialState(createDraft({ step: 'setup' })),
        status: 'active',
        level: LEVEL_READINGS.good,
      }
    case 'resume': {
      const initial = createInitialState(action.draft ?? createDraft())
      const stepIndex = resumeStepIndex(initial.draft)
      return {
        ...initial,
        status: 'active',
        stepIndex,
        seatAnchor: initial.draft.seatAnchor ?? null,
        draft: { ...initial.draft, step: SURVEY_STEPS[stepIndex].id },
      }
    }
    case 'refine': {
      const initial = createInitialState(action.draft)
      // Spots skipped last time can be measured now. Kept spots, and which of
      // them are averaged, stay exactly as saved.
      const points = initial.draft.points.map((point) =>
        point.captured ? point : { ...point, skipped: false },
      )
      return {
        ...initial,
        status: 'active',
        stepIndex: STEP_INDEX.measure,
        draft: { ...initial.draft, points, finishedEarly: false, step: 'measure' },
        seatAnchor: action.seatAnchor ?? null,
        refine: {
          profileId: action.profileId,
          kept: points.filter((point) => point.captured).length,
        },
      }
    }
    case 'restored': {
      const expected = requiredChannels(state)
      const points = state.draft.points.map((point) => {
        const channels: Partial<Record<SurveyChannel, boolean>> = {}
        let reason: string | undefined = point.restoreError
        let restored = false
        for (const channel of expected) {
          // A phone recording ("both") covers every required channel at its position.
          const capture = action.captures.find(
            (item) =>
              item.pointId === point.id && (item.channel === channel || item.channel === 'both'),
          )
          if (capture) {
            channels[channel] = true
            restored = true
            continue
          }
          if (!pointChannelDone(point, channel) && !(point.captured && !point.channels)) continue
          reason ??=
            action.failures.find(
              (failure) => failure.position === point.id && failure.channel === channel,
            )?.reason ?? 'recording is missing'
        }
        return {
          ...point,
          channels,
          captured: expected.every((channel) => channels[channel] === true),
          restored,
          restoreError: reason,
        }
      })
      const refine = state.refine
        ? { ...state.refine, kept: points.filter((point) => point.captured).length }
        : state.refine
      return { ...withDraft(state, { ...state.draft, points }), busy: null, progress: 0, refine }
    }
    case 'exit':
      return {
        ...state,
        status: 'idle',
        busy: null,
        progress: 0,
        phone: 'closed',
        error: null,
        draft: action.keepDraft ? state.draft : createDraft(),
      }
    case 'goto': {
      if (!canGoToStep(state, action.index) || state.busy) return state
      return jumpTo(state, action.index)
    }
    case 'back':
      if (state.busy || state.stepIndex === 0) return state
      return jumpTo(state, previousStepIndex(state))
    case 'next': {
      if (!canContinue(state)) return state
      const step = currentStep(state).id
      if (step === 'apply') return state
      if (step === 'measure' && capturedPoints(state).length < MIN_SPOTS) {
        return { ...state, error: `Measure at least ${MIN_SPOTS} spots.` }
      }
      const nextIndex = nextStepIndex(state)
      const nextState = jumpTo(state, nextIndex)
      if (nextIndex === STEP_INDEX.results) {
        return {
          ...nextState,
          analysis: null,
          design: null,
          verification: null,
          busy: 'analysis',
          progress: 0,
        }
      }
      return nextState
    }
    case 'setArea': {
      // A new layout would orphan recordings, so the area is fixed once a spot is captured.
      if (state.busy || capturedPoints(state).length > 0 || state.draft.area === action.area) {
        return state
      }
      return withDraft(
        { ...state, analysis: null, design: null, verification: null },
        { ...state.draft, area: action.area, points: makePoints(action.area) },
      )
    }
    case 'setSetup': {
      const { name, seat, ...setup } = action.patch
      const draft = {
        ...state.draft,
        name: name ?? state.draft.name,
        seat: seat ?? state.draft.seat,
        setup: { ...state.draft.setup, ...setup },
      }
      return withDraft(state, draft)
    }
    case 'swapOutputChannels':
      return withDraft(state, {
        ...state.draft,
        setup: { ...state.draft.setup, outputSwapped: !state.draft.setup.outputSwapped },
      })
    case 'setMic':
      return withDraft(state, {
        ...state.draft,
        micId: action.micId,
        orientation: action.orientation,
      })
    case 'setLevel':
      return { ...state, level: LEVEL_READINGS[action.level], levelLive: null, error: null }
    case 'levelReading':
      return {
        ...state,
        level: action.reading,
        levelLowered: false,
        levelLive: null,
        busy: null,
        progress: 100,
        error: null,
      }
    case 'liveLevel':
      return { ...state, levelLive: action.levelDb }
    case 'lowerTestLevel':
      return {
        ...withDraft(state, {
          ...state.draft,
          setup: { ...state.draft.setup, testLevelDbfs: action.levelDbfs },
        }),
        levelLowered: true,
      }
    case 'devicesLoading':
      return { ...state, devicesBusy: true, devicesError: null }
    case 'devicesLoaded': {
      const devices = action.devices
      if (devices.length === 0) {
        return {
          ...state,
          inputs: [],
          devicesBusy: false,
          devicesError:
            'No microphone inputs were found. Connect a measurement mic or interface and refresh.',
        }
      }
      const current = devices.find((device) => device.uid === state.draft.setup.inputUid)
      const selected = current ?? devices.find((device) => device.isDefault) ?? devices[0]
      const setup = current
        ? state.draft.setup
        : {
            ...state.draft.setup,
            input: selected.name,
            inputUid: selected.uid,
            sampleRate: Math.round(selected.nominalSampleRate),
            inputChannels: selected.inputChannels,
          }
      const loaded: SurveyState = {
        ...state,
        inputs: devices,
        devicesBusy: false,
        permissionBusy: false,
        devicesError: null,
        permission:
          action.permission ?? (state.permission === 'unknown' ? 'authorized' : state.permission),
        draft: {
          ...state.draft,
          setup: {
            ...setup,
            outputUid: action.outputUid || setup.outputUid,
            output: action.outputUid ? 'System output' : setup.output,
            outputChannels: action.outputChannels ?? setup.outputChannels,
            outputPair:
              Number.isInteger(setup.outputPair ?? 0) &&
              (setup.outputPair ?? 0) >= 0 &&
              (setup.outputPair ?? 0) % 2 === 0 &&
              (setup.outputPair ?? 0) + 1 < (action.outputChannels ?? setup.outputChannels ?? 0)
                ? setup.outputPair
                : 0,
          },
        },
      }
      // Refine keeps setup and speakers only while the output stays the same.
      const outputChanged =
        state.refine &&
        state.stepIndex > STEP_INDEX.setup &&
        action.outputUid &&
        action.outputUid !== state.draft.setup.outputUid
      if (!outputChanged) return loaded
      return { ...jumpTo(loaded, STEP_INDEX.setup), error: REFINE_OUTPUT_CHANGED }
    }
    case 'devicesFailed':
      return {
        ...state,
        devicesBusy: false,
        devicesError: action.message,
      }
    case 'permissionBusy':
      return { ...state, permissionBusy: true, error: null }
    case 'permissionLoaded':
      return { ...state, permission: action.status, permissionBusy: false }
    case 'micImported':
      return withDraft(state, {
        ...state.draft,
        importedMic: action.mic,
        orientation: action.mic.orientation ?? state.draft.orientation,
        micId: 'imported',
      })
    case 'uncapturePoint': {
      const points = state.draft.points.map((point) => {
        if (point.id !== action.id) return point
        const channels = { ...(point.channels ?? {}) }
        if (action.channel) delete channels[action.channel]
        else for (const channel of requiredChannels(state)) delete channels[channel]
        return {
          ...point,
          captured: false,
          skipped: false,
          active: true,
          channels,
        }
      })
      return {
        ...withDraft(
          {
            ...state,
            analysis: null,
            design: null,
            verification: null,
            lastCapture: null,
            error: null,
          },
          { ...state.draft, points },
        ),
        busy: null,
        progress: 0,
        levelLive: null,
      }
    }
    case 'levelDone':
      return { ...state, level: LEVEL_READINGS.good, busy: null, progress: 100 }
    case 'toggleAnchor': {
      const anchors = state.draft.anchors.includes(action.id)
        ? state.draft.anchors.filter((id) => id !== action.id)
        : [...state.draft.anchors, action.id]
      return withDraft(state, { ...state.draft, anchors })
    }
    case 'testChirps':
      return {
        ...state,
        error:
          state.draft.anchors.length >= 2
            ? null
            : 'The mic didn’t hear both speakers. Check the input or move closer.',
      }
    case 'beginCapture':
      return { ...state, busy: 'capture', progress: 0, error: null }
    case 'captureProgress':
      return { ...state, progress: clamp(action.progress, 0, 100) }
    case 'captureDone': {
      const target = action.pointId
        ? state.draft.points.find((point) => point.id === action.pointId)
        : suggestedPoint(state)
      if (!target) return { ...state, busy: null, progress: 0, levelLive: null }
      const channels: Partial<Record<SurveyChannel, boolean>> = {
        ...(target.channels ?? {}),
      }
      for (const channel of requiredChannels(state)) channels[channel] = true
      const points = state.draft.points.map((point) =>
        point.id === target.id
          ? {
              ...point,
              captured: true,
              skipped: false,
              channels,
              restored: false,
              restoreError: undefined,
            }
          : point,
      )
      const captured = points.filter((point) => point.captured).length
      const summary = action.summary ?? summaryFor(state, target.id)
      return {
        ...withDraft(
          {
            ...state,
            analysis: null,
            design: null,
            verification: null,
            lastCapture: {
              ...summary,
              pointId: target.id,
              accepted: true,
              message: summary.message || `Point ${captured} accepted`,
            },
          },
          { ...state.draft, points },
        ),
        busy: null,
        progress: 100,
        levelLive: null,
      }
    }
    case 'captureChannelDone': {
      const target = action.pointId
        ? state.draft.points.find((point) => point.id === action.pointId)
        : suggestedPoint(state)
      if (!target) return { ...state, busy: null, progress: 0, levelLive: null }
      const channels: Partial<Record<SurveyChannel, boolean>> = {
        ...(target.channels ?? {}),
        [action.channel]: true,
      }
      const complete = requiredChannels(state).every((channel) => channels[channel] === true)
      const points = state.draft.points.map((point) =>
        point.id === target.id
          ? {
              ...point,
              captured: complete,
              skipped: false,
              channels,
              restored: false,
              restoreError: complete ? undefined : point.restoreError,
            }
          : point,
      )
      const summary = action.summary ?? summaryFor(state, target.id, action.channel)
      return {
        ...withDraft(
          {
            ...state,
            analysis: null,
            design: null,
            verification: null,
            lastCapture: {
              ...summary,
              pointId: target.id,
              channel: action.channel,
              accepted: true,
              message:
                summary.message ||
                `${channelLabel(action.channel)} accepted · ${complete ? 'point complete' : 'measuring the other channel'}`,
            },
          },
          { ...state.draft, points },
        ),
        busy: complete ? null : 'capture',
        progress: complete ? 100 : state.progress,
        levelLive: null,
      }
    }
    case 'captureSettled':
      return {
        ...state,
        busy: null,
        progress: 100,
        levelLive: null,
        lastCapture: action.summary ?? state.lastCapture,
      }
    case 'captureFailed':
      return {
        ...state,
        busy: null,
        progress: 0,
        levelLive: null,
        error: action.message,
        lastCapture: {
          pointId: action.pointId ?? '',
          channel: action.channel,
          accepted: false,
          cancelled: action.cancelled ?? false,
          code: action.code,
          message: action.message,
        },
      }
    case 'pause':
      return { ...state, busy: null, progress: 0 }
    case 'finishEarly': {
      const captured = capturedPoints(state).length
      if (captured < MIN_SPOTS) {
        return { ...state, error: `Measure at least ${MIN_SPOTS} spots before stopping.` }
      }
      return {
        ...withDraft(state, { ...state.draft, finishedEarly: true, step: 'results' }),
        stepIndex: STEP_INDEX.results,
        busy: 'analysis',
        progress: 0,
        analysis: null,
        design: null,
        verification: null,
        error: null,
      }
    }
    case 'skipPoint': {
      const points = state.draft.points.map((point) =>
        point.id === action.id && point.label !== '1'
          ? { ...point, skipped: true, captured: false, channels: {} }
          : point,
      )
      return {
        ...withDraft(state, { ...state.draft, points }),
        ...staleConvergence(state, points),
        retry: null,
        analysis: null,
        design: null,
        verification: null,
        error:
          action.id === state.draft.points[0]?.id ? 'The centre point cannot be skipped.' : null,
        lastCapture: null,
      }
    }
    case 'togglePoint': {
      const point = state.draft.points.find((candidate) => candidate.id === action.id)
      if (!point) return state
      const active = activePoints(state).length
      if (point.active && active <= MIN_POINTS) {
        return { ...state, error: `At least ${MIN_POINTS} active spots are needed.` }
      }
      const points = state.draft.points.map((candidate) =>
        candidate.id === action.id ? { ...candidate, active: !candidate.active } : candidate,
      )
      return {
        ...withDraft(
          { ...state, analysis: null, design: null, verification: null },
          {
            ...state.draft,
            points,
          },
        ),
        error: null,
      }
    }
    case 'addPoints':
      return {
        ...jumpTo(state, STEP_INDEX.measure),
        analysis: null,
        design: null,
        verification: null,
      }
    case 'analysisProgress':
      return { ...state, busy: 'analysis', progress: clamp(action.progress, 0, 100) }
    case 'convergence': {
      const latest = action.convergence
      const history = (state.convergenceHistory ?? []).filter(
        (entry) => !latest || entry.spots < latest.spots,
      )
      if (latest?.changeDb != null) history.push({ spots: latest.spots, changeDb: latest.changeDb })
      return { ...state, convergence: latest, convergenceHistory: history }
    }
    case 'seatAnchor':
      // The draft keeps a copy so a resumed survey draws the rings at the same place.
      return withDraft(
        { ...state, seatAnchor: action.anchor },
        { ...state.draft, seatAnchor: action.anchor },
      )
    case 'rejectCapture': {
      const target = state.draft.points.find((point) => point.id === action.id)
      if (!target) return state
      const points = state.draft.points.map((point) =>
        point.id === action.id
          ? { ...point, captured: false, skipped: false, channels: {} }
          : point,
      )
      const attempts = state.retry?.pointId === action.id ? state.retry.attempts + 1 : 1
      return {
        ...withDraft(state, { ...state.draft, points }),
        ...staleConvergence(state, points),
        retry: { pointId: action.id, label: target.label, reason: action.reason, attempts },
        analysis: null,
        design: null,
        verification: null,
        lastCapture: null,
        error: null,
      }
    }
    case 'analysisDone':
      return {
        ...state,
        analysis: action.analysis ?? buildAnalysis(state.draft),
        busy: null,
        progress: 100,
      }
    case 'demoLoaded':
      return {
        ...state,
        status: 'active',
        stepIndex: STEP_INDEX.results,
        draft: { ...action.draft, step: 'results', updatedAt: Date.now() },
        analysis: action.analysis,
        design: action.design,
        busy: null,
        progress: 100,
        error: null,
        demo: true,
      }
    case 'setTargetPreset': {
      const preset = presetById(action.preset)
      return withDraft(
        { ...state, design: null, verification: null },
        { ...state.draft, targetPreset: action.preset, targetValues: { ...preset.values } },
      )
    }
    case 'setTargetValues':
      return withDraft(
        { ...state, design: null, verification: null },
        { ...state.draft, targetValues: { ...action.values } },
      )
    case 'setRoomTarget':
      return withDraft(
        { ...state, design: null, verification: null },
        {
          ...state.draft,
          roomTarget: normalizeRoomTarget(action.target),
          customTargetName: action.customName?.trim() || undefined,
        },
      )
    case 'setCompareTarget':
      // Only what is compared changes; the design stays.
      return withDraft(state, { ...state.draft, compareTarget: action.choice })
    case 'savedTargets':
      return withDraft(state, { ...state.draft, savedTargets: action.list })
    case 'setCorrection':
      return withDraft(
        { ...state, design: null, verification: null },
        { ...state.draft, correction: { ...state.draft.correction, ...action.patch } },
      )
    case 'designProgress':
      return { ...state, busy: 'design', progress: clamp(action.progress, 0, 100) }
    case 'designDone': {
      const analysis = state.analysis ?? buildAnalysis(state.draft)
      return {
        ...state,
        analysis,
        design: action.design ?? buildDesign(state.draft, analysis),
        busy: null,
        progress: 100,
      }
    }
    case 'saveProfile':
      return {
        ...state,
        savedProfile: withCurves(action.saved ?? makeProfile(state), state.design),
        error: null,
        busy: null,
        progress: 100,
      }
    case 'verifyProgress':
      return { ...state, busy: 'verify', progress: clamp(action.progress, 0, 100) }
    case 'verifyDone':
      return {
        ...state,
        verification: buildVerification(state.verificationOutcome, {
          latencyMs: state.design?.latencyMs,
          rt60S: state.analysis?.rt60S,
        }),
        busy: null,
        progress: 100,
      }
    case 'verificationMeasured':
      return {
        ...state,
        verification: action.verification,
        verificationOutcome: action.verification.outcome,
        busy: null,
        progress: 100,
        levelLive: null,
        error: null,
      }
    case 'setVerificationOutcome':
      return { ...state, verificationOutcome: action.outcome, verification: null }
    case 'skipVerification':
      return { ...state, accepted: true, verification: null, busy: null }
    case 'acceptVerification': {
      const verification =
        state.verification ??
        buildVerification(state.verificationOutcome, {
          latencyMs: state.design?.latencyMs,
          rt60S: state.analysis?.rt60S,
        })
      const profile = {
        ...(state.savedProfile ?? makeProfile({ ...state, verification })),
        verifiedAt: Date.now(),
        rmsDb: verification.rmsAfterDb,
        stale: verification.outcome === 'fail',
      }
      return {
        ...state,
        accepted: true,
        verification,
        savedProfile: profile,
        busy: null,
      }
    }
    case 'finishSurvey':
      return { ...state, status: 'finished', busy: null }
    case 'blindTest':
      return { ...state, blindTest: action.progress }
    case 'phoneOpen':
      return { ...state, phone: 'waiting' }
    case 'phonePaired':
      return { ...state, phone: 'paired' }
    case 'phoneFailed':
      return { ...state, phone: 'failed' }
    case 'phoneClose':
      return { ...state, phone: 'closed' }
    case 'busy':
      return { ...state, busy: action.busy, progress: action.progress ?? state.progress }
    case 'error':
      return { ...state, error: action.message, busy: null }
    case 'dismissError':
      return { ...state, error: null }
    default:
      return state
  }
}

/* ------------------------------------------------------------------ */
/* localStorage (guarded)                                             */
/* ------------------------------------------------------------------ */
