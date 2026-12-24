import { saveRoomTargetAs } from '@/lib/roomTargets'
import { lowerTestLevel, micGainKind, readingClipped, testLevelDbfs } from '@/lib/levelPrompts'
import { measureErrorCopy, micFileErrorCopy, normalizeMeasureError } from '@/lib/measureApi'
import type {
  AnalysisResult,
  SavedRoomProfile,
  SurveyBusy,
  SurveyCapture,
  SurveyDraft,
  SurveyEngine,
  SurveyState,
} from './types'
import { STEP_INDEX } from './flow'
import { createApplyTasks } from './engineApply'
import { createCaptureTask } from './engineCapture'
import {
  DRAFT_STORAGE_KEY,
  clearSavedDraft,
  isKeptForRefine,
  loadSavedDraft,
  saveRefineRecord,
  saveRoomProfile,
  writeJson,
} from './storage'
import { createDraft } from './draft'
import {
  activePoints,
  canGoToStep,
  createInitialState,
  pointChannelDone,
  requiredChannels,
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
  /** Counts each Stop, which can fall between two sweeps where the desktop has nothing to end. */
  let stops = 0
  const stopSweep = async () => {
    stops += 1
    await providers?.cancelCapture?.(state.draft).catch(() => undefined)
  }
  /** Returns a check whether a Stop came after this call. */
  const watchStop = () => {
    const before = stops
    return () => stops !== before
  }
  /** The person left, so nothing that still ends may write the draft again. */
  let left = false
  const emit = () => {
    for (const listener of listeners) listener(state)
  }
  /** The survey as the saved room holds it: the recordings of these spots stay. */
  let recorded = options.refine ? options.initialDraft : null
  /** The last draft save failed; the badge follows the last save, good or not. */
  let draftSaveFailed = false
  /** The stored draft is another survey's while this one is a refine, a check or the demo. */
  const ownsStoredDraft = () => !state.refine && !state.verify && !state.demo
  const persistDraft = () => {
    if (!persist || left) return
    // A refine, or a survey whose filter is saved, is never a draft to resume: the
    // hub's Discard would free the captures its refine record still needs.
    if (!ownsStoredDraft() || state.savedProfile) return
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
  /** Ends what plays, and what would play next. */
  const stopAll = () => {
    clearTimer()
    if (state.busy === 'capture' || state.busy === 'level' || state.busy === 'verify') {
      void stopSweep()
    } else stops += 1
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
  /** Free the recordings of a survey, unless a saved room uses them. */
  const releaseSurvey = (draft: SurveyDraft) => {
    if (!isKeptForRefine(draft.id)) void providers?.release?.(draft).catch(() => undefined)
  }
  /** The filter is saved and on: its survey is kept for Refine and is no draft any more. */
  const settleSaved = (profile: SavedRoomProfile) => {
    saveRoomProfile(profile)
    // A survey without recordings (the demo) has nothing to refine.
    if (profile.profileId && captures.size > 0) {
      const previous = saveRefineRecord(profile.profileId, {
        // The profile keeps the named targets now and may change them later.
        draft: { ...state.draft, savedTargets: undefined, customTargetName: undefined },
        seatAnchor: state.seatAnchor ?? null,
      })
      if (previous) releaseSurvey(previous.draft)
      recorded = state.draft
    }
    if (ownsStoredDraft()) clearSavedDraft()
  }
  const acceptVerification = () => {
    stopAll()
    commit({ type: 'acceptVerification' })
    if (state.savedProfile) saveRoomProfile(state.savedProfile)
    releaseSurvey(state.draft)
    captures.clear()
    if (ownsStoredDraft()) clearSavedDraft()
  }
  const applyTasks = createApplyTasks({
    providers,
    getState: () => state,
    commit,
    settleSaved,
    watchStop,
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
  const loadDevicesTask = createLoadDevices({ providers, captures, getState: () => state, commit })
  const captureTask = createCaptureTask({
    providers,
    captures,
    getState: () => state,
    commit,
    clearTimer,
    simulateCapture: () => run('capture'),
    updateConvergence,
    loadDevices: loadDevicesTask,
    watchStop,
  })
  const deviceSwaps = createDeviceSwaps({ getState: () => state, commit })
  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener)
      left = false
      return () => listeners.delete(listener)
    },
    startSurvey() {
      clearTimer()
      // The page asks before a draft with measured spots goes, and deletes it then.
      if (!state.draft.points.some((point) => point.captured)) releaseSurvey(state.draft)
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
      if (providers?.cancelCapture) return stopSweep()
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
      commit({ type: 'start', demo: true })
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
      stopAll()
      // A save under way cannot be taken back: it settles the draft and the recordings itself.
      if (state.busy === 'save') return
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
          releaseAddedSpots(state.draft.id, [...captures.values()], recorded)
        }
        captures.clear()
        commit({ type: 'exit', keepDraft })
        return
      }
      // "Keep draft & exit" is a pause: keep the desktop IRs alive so the
      // survey can resume in this session. Discarding frees them immediately.
      if (!keepDraft) releaseSurvey(state.draft)
      captures.clear()
      commit({ type: 'exit', keepDraft })
      if (!keepDraft && ownsStoredDraft()) clearSavedDraft()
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
      releaseSpot(state.draft.id, id, recorded)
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
    acceptVerification,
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
      stopAll()
      if (state.savedProfile && !state.accepted) acceptVerification()
      left = true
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
