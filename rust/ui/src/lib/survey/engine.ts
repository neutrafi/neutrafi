import { ApiError } from '@/lib/api'
import { saveRoomTargetAs } from '@/lib/roomTargets'
import { lowerTestLevel, micGainKind, readingClipped, testLevelDbfs } from '@/lib/levelPrompts'
import {
  measureErrorCopy,
  measureErrorDetail,
  micFileErrorCopy,
  normalizeMeasureError,
} from '@/lib/measureApi'
import type {
  AnalysisResult,
  CaptureSummary,
  SurveyBusy,
  SurveyCapture,
  SurveyChannel,
  SurveyEngine,
  SurveyState,
} from './types'
import { STEP_INDEX } from './flow'
import { createApplyTasks } from './engineApply'
import {
  DRAFT_STORAGE_KEY,
  clearSavedDraft,
  loadSavedDraft,
  saveRefineRecord,
  saveRoomProfile,
  writeJson,
} from './storage'
import { createDraft } from './draft'
import {
  activePoints,
  canGoToStep,
  channelLabel,
  createInitialState,
  pointChannelDone,
  pointChannelsComplete,
  replacedDeviceHold,
  requiredChannels,
  suggestedPoint,
} from './selectors'
import { micKey } from './surveyMic'
import { normalizePermission, surveyReducer } from './reducer'
import {
  captureKey,
  createDeviceSwaps,
  createLoadDevices,
  createRestoreCaptures,
  providerError,
} from './engineTasks'
import { releaseAddedSpots, releaseSpot } from './refineDiscard'
import type { SurveyAction } from './reducer'
import type { SimulatedBusy, SurveyEngineOptions } from './engineTypes'
import { SIMULATED_RUNS } from './engineTypes'
/** Capture errors that mean the audio device went away mid-survey. */
const DEVICE_GONE_CODES = new Set(['measure.core_audio', 'measure.backend'])
/**
 * Deterministic mock implementation. Every simulated run advances a progress
 * value on a timer, then resolves into the same state the real engine will
 * produce. `tickMs` is injectable so tests stay fast.
 */
export function createSurveyEngineCore(options: SurveyEngineOptions = {}): SurveyEngine {
  const tickMs = Math.max(1, options.tickMs ?? 70)
  const ticks = Math.max(2, options.ticks ?? 10)
  const persist = options.persist ?? true
  const providers = options.providers
  let state = createInitialState(options.initialDraft ?? loadSavedDraft() ?? createDraft())
  const listeners = new Set<(state: SurveyState) => void>()
  let timer: ReturnType<typeof setInterval> | null = null
  let levelTimer: ReturnType<typeof setInterval> | null = null
  /** Captured IRs stay in memory: never persisted and never rendered raw. */
  const captures = new Map<string, SurveyCapture>()
  const emit = () => {
    for (const listener of listeners) listener(state)
  }
  /** True once a refine record owns this survey's captures; nothing may release them. */
  let keptForRefine = false
  /** The last draft save failed; the badge follows the last save, good or not. */
  let draftSaveFailed = false
  const persistDraft = () => {
    if (!persist) return
    // A refine, or a survey kept for refining, is never a draft to resume: the
    // hub's Discard would free the captures its refine record still needs.
    if (state.refine || state.accepted || state.verify) return
    if (state.status === 'active') draftSaveFailed = !writeJson(DRAFT_STORAGE_KEY, state.draft)
  }
  const commit = (action: SurveyAction) => {
    state = surveyReducer(state, action)
    persistDraft()
    if (state.draftSaveFailed !== draftSaveFailed) state = { ...state, draftSaveFailed }
    emit()
  }
  const clearTimer = () => {
    if (timer !== null) {
      clearInterval(timer)
      timer = null
    }
    if (levelTimer !== null) {
      clearInterval(levelTimer)
      levelTimer = null
    }
  }
  /** Advance a simulated run: `ticks` progress steps, then its done action. */
  const run = (busy: SimulatedBusy) =>
    new Promise<void>((resolve) => {
      const script = SIMULATED_RUNS[busy]
      clearTimer()
      commit({ type: 'busy', busy, progress: 0 })
      let step = 0
      timer = setInterval(() => {
        step += 1
        const progress = Math.round((step / ticks) * 100)
        commit(script.progress(progress))
        if (step >= ticks) {
          clearTimer()
          commit(script.done)
          emit()
          resolve()
        }
      }, tickMs)
    })
  const runProvider = <T>(
    busy: Exclude<SurveyBusy, null>,
    task: () => Promise<T>,
    done: (value: T) => void,
  ) =>
    new Promise<void>((resolve) => {
      clearTimer()
      commit({ type: 'busy', busy })
      void task()
        .then((value) => {
          done(value)
          emit()
          resolve()
        })
        .catch((error: unknown) => {
          commit({ type: 'error', message: providerError(error) })
          resolve()
        })
    })
  /** The recordings of ticked spots. A spot with one speaker missing does not count. */
  const usedCaptures = () =>
    Array.from(captures.values()).filter(({ pointId, channel }) => {
      const point = activePoints(state).find((candidate) => candidate.id === pointId)
      return point !== undefined && pointChannelDone(point, channel)
    })
  let convergenceRun = 0
  const commitConvergence = ({ room }: AnalysisResult) => {
    const { convergence } = (room ?? {}) as Pick<SurveyState, 'convergence'>
    commit({ type: 'convergence', convergence: convergence ?? null })
  }
  const analyzeWithProvider = (): Promise<void> => {
    if (!providers?.analyze) {
      return run('analysis')
    }
    convergenceRun += 1
    const used = usedCaptures()
    return runProvider(
      'analysis',
      () => providers.analyze!(state.draft, used),
      (result) => {
        if (state.busy !== 'analysis') return
        const now = usedCaptures()
        // The spots changed during the analysis: it is no longer their average.
        if (now.length !== used.length || now.some((capture) => !used.includes(capture))) {
          void analyzeWithProvider()
          return
        }
        commit({ type: 'analysisDone', analysis: result.analysis })
        commitConvergence(result.analysis)
        if (result.design) commit({ type: 'designDone', design: result.design })
      },
    )
  }
  /**
   * Analyse every capture after each finished spot so the measure step can
   * offer Continue once the average settles. Failures leave the fixed
   * minimum and cap in charge.
   */
  const updateConvergence = async () => {
    // A newer run, or a discarded spot, makes this one stale.
    const run = ++convergenceRun
    if (!providers?.analyze || activePoints(state).length < 2) return
    try {
      const result = await providers.analyze(state.draft, usedCaptures())
      if (run === convergenceRun) commitConvergence(result.analysis)
    } catch {
      // The stop rule falls back to the minimum and cap.
    }
  }
  const autoAnalyze = () => {
    void analyzeWithProvider()
  }
  const runMeasured = <T>(
    busy: Exclude<SurveyBusy, null>,
    task: () => Promise<T>,
    done: (value: T) => void,
  ) =>
    new Promise<void>((resolve) => {
      clearTimer()
      commit({ type: 'busy', busy, progress: 5 })
      let progress = 5
      levelTimer = setInterval(() => {
        progress = Math.min(92, progress + 4)
        commit({ type: 'busy', busy, progress })
      }, 150)
      void task()
        .then((value) => {
          clearTimer()
          done(value)
          emit()
        })
        .catch((error: unknown) => {
          clearTimer()
          commit({ type: 'liveLevel', levelDb: null })
          const stopped =
            busy === 'level' && normalizeMeasureError(error).code === 'measure.cancelled'
          commit(stopped ? { type: 'pause' } : { type: 'error', message: measureErrorCopy(error) })
        })
        .finally(() => resolve())
    })
  const applyTasks = createApplyTasks({
    providers,
    getState: () => state,
    commit,
    simulateVerify: () => run('verify'),
    runProvider,
    runMeasured,
  })
  const levelTask = () => {
    if (!providers?.levelCheck) {
      return run('level')
    }
    return runMeasured(
      'level',
      () => providers.levelCheck!(state.draft, (levelDb) => commit({ type: 'liveLevel', levelDb })),
      (reading) => {
        commit({ type: 'levelReading', reading })
        // A fixed-gain mic has no knob to turn down, so the test plays quieter instead.
        if (readingClipped(reading) && micGainKind(state.draft, state.inputs) === 'fixed') {
          const lower = lowerTestLevel(testLevelDbfs(state.draft))
          if (lower !== null) commit({ type: 'lowerTestLevel', levelDbfs: lower })
        }
      },
    )
  }
  /** Design the filter from the measured spots and the current settings. */
  const designTask = (): Promise<void> => {
    if (!providers?.design) {
      return run('design')
    }
    const design = (): Promise<void> => {
      const draft = state.draft
      const analysis = state.analysis
      if (!analysis) {
        commit({ type: 'error', message: 'Analyse the spots before designing the correction.' })
        return Promise.resolve()
      }
      return runProvider(
        'design',
        () => providers.design!(draft, analysis),
        (result) => {
          // Settings changed while this filter was designed: it no longer matches them.
          if (
            state.draft.correction !== draft.correction ||
            state.draft.roomTarget !== draft.roomTarget
          ) {
            void design()
            return
          }
          commit({ type: 'designDone', design: result })
        },
      )
    }
    return design()
  }
  /** Restore only recordings that actually survived on disk. */
  const restoreCaptures = createRestoreCaptures({
    providers,
    captures,
    getState: () => state,
    commit,
  })
  const captureTask = (pointId?: string, onlyChannel?: SurveyChannel) => {
    const point = pointId
      ? (state.draft.points.find((candidate) => candidate.id === pointId) ?? null)
      : suggestedPoint(state)
    if (!point) return Promise.resolve()
    // A vanished mic pauses measuring until its replacement, file and level are known.
    if (replacedDeviceHold(state)) return Promise.resolve()
    if (!providers?.capture) {
      return run('capture')
    }
    const pending = requiredChannels(state).filter(
      (channel) => (!onlyChannel || channel === onlyChannel) && !pointChannelDone(point, channel),
    )
    if (pending.length === 0) return Promise.resolve()
    clearTimer()
    commit({ type: 'beginCapture' })
    commit({ type: 'liveLevel', levelDb: null })
    return (async () => {
      let last: CaptureSummary | undefined
      for (let index = 0; index < pending.length; index += 1) {
        const channel = pending[index]
        const base = (index / pending.length) * 100
        const outcome = await providers.capture!(
          state.draft,
          point,
          channel,
          (levelDb) => commit({ type: 'liveLevel', levelDb }),
          (value) =>
            commit({
              type: 'captureProgress',
              progress: Math.min(99, Math.round(base + (value * 100) / pending.length)),
            }),
        )
        if (!outcome.capture) {
          throw new ApiError({
            code: 'measure.no_signal',
            message: `The ${channelLabel(channel)} sweep finished without a usable capture.`,
          })
        }
        captures.set(captureKey(point.id, channel), outcome.capture)
        last = outcome.summary
        commit({
          type: 'captureChannelDone',
          summary: outcome.summary,
          pointId: point.id,
          channel,
        })
      }
      clearTimer()
      const current = state.draft.points.find((candidate) => candidate.id === point.id)
      if (!current || !pointChannelsComplete(state, current)) {
        commit({ type: 'captureSettled', summary: last })
      } else {
        void updateConvergence()
      }
    })().catch((error: unknown) => {
      clearTimer()
      const apiError = normalizeMeasureError(error)
      commit({
        type: 'captureFailed',
        message: measureErrorCopy(error),
        cancelled: apiError.code === 'measure.cancelled',
        channel: onlyChannel,
        pointId: point.id,
        code: apiError.code,
        detail: measureErrorDetail(error),
      })
      // Re-read the devices so a vanished mic is named and held for confirmation.
      if (DEVICE_GONE_CODES.has(apiError.code)) void loadDevicesTask()
      if (apiError.code === 'measure.permission') {
        // Setup shows Allow microphone and Open System Settings for a revoked permission.
        void loadDevicesTask()
        commit({ type: 'goto', index: STEP_INDEX.setup })
      }
    })
  }

  const loadDevicesTask = createLoadDevices({ providers, captures, getState: () => state, commit })
  const deviceSwaps = createDeviceSwaps({ getState: () => state, commit })
  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    startSurvey() {
      clearTimer()
      void providers?.release?.(state.draft).catch(() => undefined)
      captures.clear()
      clearSavedDraft()
      commit({ type: 'start' })
    },
    resumeSurvey() {
      clearTimer()
      captures.clear()
      commit({ type: 'resume', draft: options.initialDraft ?? loadSavedDraft() })
      restoreCaptures()
    },
    startVerify() {
      clearTimer()
      captures.clear()
      commit({
        type: 'verifyStart',
        draft: options.initialDraft ?? createDraft(),
        profileId: options.verify?.profileId ?? '',
      })
    },
    refineSurvey() {
      const draft = options.initialDraft
      if (!options.refine || !draft) return
      clearTimer()
      captures.clear()
      commit({ type: 'refine', ...options.refine, draft })
      restoreCaptures()
      // Without an answer the refine keeps the target of its draft.
      void providers
        ?.roomTarget?.(options.refine.profileId)
        .then((target) => target && commit({ type: 'refineTarget', target }))
        .catch(() => undefined)
    },
    loadDevices: loadDevicesTask,
    async requestPermission() {
      if (!providers?.requestPermission) return
      commit({ type: 'permissionBusy' })
      try {
        const result = await providers.requestPermission()
        const status = normalizePermission(result.authorized ? 'authorized' : result.status)
        commit({ type: 'permissionLoaded', status })
        if (status === 'authorized') await loadDevicesTask()
        else {
          commit({
            type: 'error',
            message:
              'Microphone access was not granted. Open System Settings › Privacy & Security › Microphone and enable Neutrafi.',
          })
        }
      } catch (error: unknown) {
        commit({ type: 'permissionLoaded', status: 'denied' })
        commit({ type: 'error', message: measureErrorCopy(error) })
      }
    },
    ...deviceSwaps,
    async importMic(text, fileName) {
      if (!providers?.importMic) return false
      try {
        const mic = await providers.importMic(text, fileName)
        commit({ type: 'micImported', mic })
        return true
      } catch (error: unknown) {
        commit({ type: 'error', message: micFileErrorCopy(error) })
        return false
      }
    },
    async cancelCapture() {
      if (state.busy !== 'capture' && state.busy !== 'level' && state.busy !== 'verify') return
      if (providers?.cancelCapture) {
        await providers.cancelCapture(state.draft).catch(() => undefined)
        return
      }
      clearTimer()
      commit({ type: 'pause' })
    },
    async retryPoint(id, channel) {
      if (state.busy) return
      // One spot has one mic, so after a replacement both speakers are measured again.
      const mic = state.draft.points.find((point) => point.id === id)?.mic
      if (mic && mic !== micKey(state.draft.setup)) channel = undefined
      const channels = channel ? [channel] : requiredChannels(state)
      for (const candidate of channels) captures.delete(captureKey(id, candidate))
      commit({ type: 'uncapturePoint', id, channel })
      if (state.stepIndex !== STEP_INDEX.measure) {
        if (!canGoToStep(state, STEP_INDEX.measure)) return
        commit({ type: 'goto', index: STEP_INDEX.measure })
      }
      await captureTask(id, channel)
    },
    async rejectCapture(id, reason) {
      if (state.busy) return
      // Nothing recorded at a rejected spot reaches the analysis.
      for (const channel of requiredChannels(state)) captures.delete(captureKey(id, channel))
      releaseSpot(state.draft.id, id)
      commit({ type: 'rejectCapture', id, reason })
      void updateConvergence()
      if (state.retry?.attempts === 1) await captureTask(id)
    },
    setSeatAnchor(anchor) {
      commit({ type: 'seatAnchor', anchor })
    },
    async startDemo() {
      clearTimer()
      captures.clear()
      commit({ type: 'start' })
      if (!providers?.demo) {
        commit({ type: 'error', message: 'The demo room is unavailable.' })
        return
      }
      await runProvider(
        'analysis',
        () => providers.demo!(state.draft),
        (result) =>
          commit({
            type: 'demoLoaded',
            draft: result.draft,
            analysis: result.analysis,
            design: result.design,
          }),
      )
    },
    exitSurvey(keepDraft) {
      clearTimer()
      if (state.busy === 'capture' || state.busy === 'level' || state.busy === 'verify') {
        void providers?.cancelCapture?.(state.draft).catch(() => undefined)
      }
      if (state.verify) {
        // A check never owns the saved draft, refine record or recordings.
        captures.clear()
        commit({ type: 'exit', keepDraft: false })
        return
      }
      const refine = state.refine
      if (refine) {
        // The refine record owns the captures, so nothing is released. Keeping
        // the draft keeps the new spots for the next Refine.
        if (keepDraft) {
          saveRefineRecord(refine.profileId, {
            draft: state.draft,
            seatAnchor: state.seatAnchor ?? null,
            roomTarget: refine.roomTarget,
          })
        } else {
          // Discard frees only the spots this refine added; the record's own stay.
          releaseAddedSpots(state.draft.id, [...captures.values()], options.initialDraft)
        }
        captures.clear()
        commit({ type: 'exit', keepDraft })
        return
      }
      // "Keep draft & exit" is a pause: keep the desktop IRs alive so the
      // survey can resume in this session. Discarding frees them immediately.
      if (!keepDraft && !keptForRefine) {
        void providers?.release?.(state.draft).catch(() => undefined)
      }
      captures.clear()
      commit({ type: 'exit', keepDraft })
      if (!keepDraft) clearSavedDraft()
    },
    goToStep(index) {
      commit({ type: 'goto', index })
    },
    next() {
      const before = state.stepIndex
      commit({ type: 'next' })
      if (state.stepIndex === before && state.error) return
      if (state.stepIndex === STEP_INDEX.results && state.busy === 'analysis' && !state.analysis) {
        autoAnalyze()
      }
    },
    back() {
      commit({ type: 'back' })
    },
    setArea(area) {
      commit({ type: 'setArea', area })
    },
    setSetup(patch) {
      commit({ type: 'setSetup', patch })
    },
    swapOutputChannels() {
      commit({ type: 'swapOutputChannels' })
    },
    setMic(micId, orientation) {
      commit({ type: 'setMic', micId, orientation })
    },
    setLevelState(level) {
      commit({ type: 'setLevel', level })
    },
    checkLevel: levelTask,
    setSpeakerCheck(check) {
      commit({ type: 'setSpeakerCheck', check })
    },
    startCapturing() {
      commit({ type: 'beginCapture' })
    },
    capturePoint: captureTask,
    pause() {
      clearTimer()
      commit({ type: 'pause' })
    },
    finishEarly() {
      commit({ type: 'finishEarly' })
      if (state.busy === 'analysis' && !state.analysis) autoAnalyze()
    },
    skipPoint(id) {
      if (id === state.draft.points[0]?.id) {
        commit({ type: 'skipPoint', id })
        return
      }
      for (const channel of requiredChannels(state)) captures.delete(captureKey(id, channel))
      releaseSpot(state.draft.id, id, state.refine && options.initialDraft)
      commit({ type: 'skipPoint', id })
      void updateConvergence()
    },
    togglePoint(id) {
      commit({ type: 'togglePoint', id })
    },
    addPoints() {
      commit({ type: 'addPoints' })
    },
    analyze() {
      return analyzeWithProvider()
    },
    setTargetPreset(preset) {
      commit({ type: 'setTargetPreset', preset })
    },
    setTargetValues(values) {
      commit({ type: 'setTargetValues', values })
    },
    setRoomTarget(target, customName) {
      commit({ type: 'setRoomTarget', target, customName })
    },
    async saveTargetAs(name) {
      const result = saveRoomTargetAs(state.draft.savedTargets ?? [], name, state.draft.roomTarget)
      if (!result.ok) throw new Error(result.error)
      commit({ type: 'savedTargets', list: result.list })
    },
    setCompareTarget(choice) {
      commit({ type: 'setCompareTarget', choice })
    },
    setCorrection(patch) {
      commit({ type: 'setCorrection', patch })
      // The change dropped the filter. A design under way starts over by itself.
      if (state.analysis && state.busy === null) void designTask()
    },
    designCorrection: designTask,
    togglePreview(active = true) {
      commit({
        type: 'error',
        message: active ? 'Preview only, not saved' : 'Preview stopped',
      })
    },
    ...applyTasks,
    setVerificationOutcome(outcome) {
      commit({ type: 'setVerificationOutcome', outcome })
    },
    acceptVerification() {
      commit({ type: 'acceptVerification' })
      const profile = state.savedProfile
      if (profile) saveRoomProfile(profile)
      // Keep the survey and its captures so Refine can add spots to this
      // profile later. A survey without recordings (the demo) has nothing to refine.
      if (profile?.profileId && captures.size > 0) {
        const previous = saveRefineRecord(profile.profileId, {
          // The profile keeps the named targets now and may change them later.
          draft: { ...state.draft, savedTargets: undefined, customTargetName: undefined },
          seatAnchor: state.seatAnchor ?? null,
        })
        keptForRefine = true
        if (previous && previous.draft.id !== state.draft.id) {
          void providers?.release?.(previous.draft).catch(() => undefined)
        }
      } else {
        void providers?.release?.(state.draft).catch(() => undefined)
      }
      captures.clear()
      if (!state.refine) clearSavedDraft()
    },
    finish() {
      commit({ type: 'finishSurvey' })
    },
    setBlindTest(progress) {
      commit({ type: 'blindTest', progress })
    },
    openPhone() {
      commit({ type: 'phoneOpen' })
    },
    pairPhone() {
      commit({ type: 'phonePaired' })
    },
    failPhone() {
      commit({ type: 'phoneFailed' })
    },
    closePhone() {
      commit({ type: 'phoneClose' })
    },
    dismissError() {
      commit({ type: 'dismissError' })
    },
    dispose() {
      clearTimer()
      if (state.busy === 'capture' || state.busy === 'level' || state.busy === 'verify') {
        void providers?.cancelCapture?.(state.draft).catch(() => undefined)
      }
      listeners.clear()
    },
  }
}

export type {
  SurveyCaptureOutcome,
  SurveyEngineOptions,
  SurveyProviders,
  SurveyVerificationOutcome,
} from './engineTypes'
