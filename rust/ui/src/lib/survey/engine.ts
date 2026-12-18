import { ApiError } from '@/lib/api'
import { saveRoomTargetAs } from '@/lib/roomTargets'
import { lowerTestLevel, micGainKind, readingClipped, testLevelDbfs } from '@/lib/levelPrompts'
import { measureErrorCopy, normalizeMeasureError } from '@/lib/measureApi'
import type { MeasureInputDevice } from '@/lib/measureApi'
import type {
  AnalysisResult,
  CaptureSummary,
  CorrectionDesign,
  ImportedMicInfo,
  LevelReading,
  SavedRoomProfile,
  SurveyBusy,
  SurveyCapture,
  SurveyChannel,
  SurveyDraft,
  SurveyEngine,
  SurveyPoint,
  SurveyState,
  VerificationResult,
} from './types'
import { STEP_INDEX } from './flow'
import {
  DRAFT_STORAGE_KEY,
  clearSavedDraft,
  loadSavedDraft,
  saveRefineRecord,
  saveRoomProfile,
  writeJson,
} from './storage'
import { createDemoDraft, createDraft } from './draft'
import {
  canGoToStep,
  capturedPoints,
  channelLabel,
  createInitialState,
  isDemoSurvey,
  pointChannelDone,
  pointChannelsComplete,
  requiredChannels,
  suggestedPoint,
} from './selectors'
import { buildAnalysis, buildDesign } from './curves'
import { normalizePermission, surveyReducer } from './reducer'
import type { SurveyAction } from './reducer'

interface SurveyProviderInput {
  draft: SurveyDraft
  /** A refine replaces this saved room profile instead of creating one. */
  profileId?: string
  analysis: AnalysisResult | null
  design: CorrectionDesign | null
  verification: VerificationResult | null
}

/**
 * Optional real-backend hooks. The mock engine falls back to its deterministic
 * builders when a hook is absent, so browser mode keeps working unchanged.
 */
export interface SurveyCaptureOutcome {
  capture: SurveyCapture | null
  summary: CaptureSummary
  analysisHint?: { directDelayMs: number | null; snrDb: number | null; rt60S: number | null }
}

export interface SurveyVerificationOutcome {
  verification: VerificationResult
}

export interface SurveyProviders {
  analyze?(
    draft: SurveyDraft,
    captures: SurveyCapture[],
  ): Promise<{ analysis: AnalysisResult; design?: CorrectionDesign | null }>
  design?(draft: SurveyDraft, analysis: AnalysisResult): Promise<CorrectionDesign>
  save?(input: SurveyProviderInput): Promise<SavedRoomProfile>
  demo?(
    draft: SurveyDraft,
  ): Promise<{ draft: SurveyDraft; analysis: AnalysisResult; design: CorrectionDesign | null }>
  restore?(draft: SurveyDraft): Promise<{
    restored: SurveyCapture[]
    failures: Array<{ position: string; channel: string; reason: string }>
  }>
  /** Live measurement hooks; absent in the plain mock engine. */
  listInputs?(): Promise<MeasureInputDevice[]>
  permission?(): Promise<{ status: string; authorized: boolean }>
  requestPermission?(): Promise<{ status: string; authorized: boolean }>
  defaultOutput?(): Promise<{ uid: string; outputChannels?: number } | null>
  levelCheck?(
    draft: SurveyDraft,
    onLevel?: (levelDb: number) => void,
    onProgress?: (progress: number) => void,
  ): Promise<LevelReading>
  capture?(
    draft: SurveyDraft,
    point: SurveyPoint,
    channel: SurveyChannel,
    onLevel?: (levelDb: number) => void,
    onProgress?: (progress: number) => void,
  ): Promise<SurveyCaptureOutcome>
  cancelCapture?(draft: SurveyDraft): Promise<void>
  /** Free the desktop-side IRs when the survey is cancelled or completed. */
  release?(draft: SurveyDraft): Promise<void>
  verify?(draft: SurveyDraft, design: CorrectionDesign | null): Promise<SurveyVerificationOutcome>
  importMic?(text: string, fileName: string): Promise<ImportedMicInfo>
}

export interface SurveyEngineOptions {
  tickMs?: number
  ticks?: number
  persist?: boolean
  initialDraft?: SurveyDraft | null
  providers?: SurveyProviders
  /** Refine the saved room profile `profileId`; `initialDraft` is its kept survey. */
  refine?: { profileId: string; seatAnchor?: { xM: number; yM: number } | null }
}

/** The busy states the mock engine simulates on a timer. */
type SimulatedBusy = 'analysis' | 'verify' | 'level' | 'capture' | 'design'

/**
 * What each simulated run shows while it ticks, and the action that ends it.
 * Adding a run means adding a row here and calling `run` with its key.
 */
const SIMULATED_RUNS: Record<
  SimulatedBusy,
  { progress: (progress: number) => SurveyAction; done: SurveyAction }
> = {
  analysis: {
    progress: (progress) => ({ type: 'analysisProgress', progress }),
    done: { type: 'analysisDone' },
  },
  verify: {
    progress: (progress) => ({ type: 'verifyProgress', progress }),
    done: { type: 'verifyDone' },
  },
  level: {
    progress: (progress) => ({ type: 'busy', busy: 'level', progress }),
    done: { type: 'levelDone' },
  },
  capture: {
    progress: (progress) => ({ type: 'captureProgress', progress }),
    done: { type: 'captureDone' },
  },
  design: {
    progress: (progress) => ({ type: 'designProgress', progress }),
    done: { type: 'designDone' },
  },
}

/**
 * Deterministic mock implementation. Every simulated run advances a progress
 * value on a timer, then resolves into the same state the real engine will
 * produce. `tickMs` is injectable so tests stay fast.
 */
export function createMockSurveyEngine(options: SurveyEngineOptions = {}): SurveyEngine {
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
  const persistDraft = () => {
    if (!persist) return
    // A refine, or a survey kept for refining, is never a draft to resume: the
    // hub's Discard would free the captures its refine record still needs.
    if (state.refine || state.accepted) return
    if (state.status === 'active') writeJson(DRAFT_STORAGE_KEY, state.draft)
  }
  const commit = (action: SurveyAction) => {
    state = surveyReducer(state, action)
    persistDraft()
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
  const providerError = (error: unknown) => (error instanceof Error ? error.message : String(error))
  const runProvider = <T>(
    busy: Exclude<SurveyBusy, null>,
    task: () => Promise<T>,
    done: (value: T) => void,
  ) =>
    new Promise<void>((resolve) => {
      clearTimer()
      commit({ type: 'busy', busy, progress: 10 })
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
  const analyzeWithProvider = () => {
    if (!providers?.analyze) {
      return run('analysis')
    }
    return runProvider(
      'analysis',
      () => providers.analyze!(state.draft, Array.from(captures.values())),
      (result) => {
        commit({ type: 'analysisDone', analysis: result.analysis })
        if (result.design) commit({ type: 'designDone', design: result.design })
      },
    )
  }
  /**
   * Analyse every capture after each finished spot so the measure step can
   * offer Continue once the average settles. Failures leave the fixed
   * minimum and cap in charge.
   */
  let convergenceRun = 0
  const updateConvergence = async () => {
    // A newer run, or a discarded spot, makes this one stale.
    const run = ++convergenceRun
    if (!providers?.analyze || capturedPoints(state).length < 2) return
    try {
      const result = await providers.analyze(state.draft, Array.from(captures.values()))
      if (run !== convergenceRun) return
      const room = result.analysis.room as { convergence?: SurveyState['convergence'] } | undefined
      commit({ type: 'convergence', convergence: room?.convergence ?? null })
    } catch {
      // The stop rule falls back to the minimum and cap.
    }
  }
  const autoAnalyze = () => {
    void analyzeWithProvider()
  }
  const persistSaved = (saved: SavedRoomProfile) => {
    commit({ type: 'saveProfile', saved })
    if (state.savedProfile) saveRoomProfile(state.savedProfile)
  }
  const saveWithProvider = () => {
    if (!providers?.save) {
      commit({ type: 'saveProfile' })
      if (state.savedProfile) saveRoomProfile(state.savedProfile)
      return
    }
    return runProvider(
      'save',
      () =>
        providers.save!({
          draft: state.draft,
          profileId: state.refine?.profileId,
          analysis: state.analysis,
          design: state.design,
          verification: state.verification,
        }),
      persistSaved,
    )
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
          commit({ type: 'error', message: measureErrorCopy(error) })
        })
        .finally(() => resolve())
    })
  const verifyRun = () => {
    // A demo has no seat: skip the sweep and let Apply finish without a verdict.
    if (isDemoSurvey(state)) {
      commit({ type: 'skipVerification' })
      return Promise.resolve()
    }
    if (!providers?.verify) {
      return run('verify')
    }
    return runMeasured(
      'verify',
      () => providers.verify!(state.draft, state.design),
      (result) => commit({ type: 'verificationMeasured', verification: result.verification }),
    )
  }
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
  const captureKey = (pointId: string, channel: SurveyChannel) => `${pointId}:${channel}`
  /** Restore only recordings that actually survived on disk. */
  const restoreCaptures = () => {
    if (!providers?.restore) return
    const surveyId = state.draft.id
    commit({ type: 'busy', busy: 'capture' })
    void providers
      .restore(state.draft)
      .then((result) => {
        if (state.status !== 'active' || state.draft.id !== surveyId) return
        captures.clear()
        const accepted = result.restored.filter((capture) => {
          const point = state.draft.points.find((item) => item.id === capture.pointId)
          if (!point || capture.handle !== `${surveyId}/${capture.pointId}/${capture.channel}`) {
            return false
          }
          // The desktop has already picked the newest recording per position, so
          // a phone recording is accepted even when the draft never saved it.
          if (capture.channel === 'both') return true
          return (
            requiredChannels(state).includes(capture.channel) &&
            (pointChannelDone(point, capture.channel) || (point.captured && !point.channels))
          )
        })
        for (const capture of accepted)
          captures.set(captureKey(capture.pointId, capture.channel), capture)
        commit({ type: 'restored', captures: accepted, failures: result.failures })
      })
      .catch((error: unknown) => {
        if (state.status !== 'active' || state.draft.id !== surveyId) return
        const reason = providerError(error)
        const failures = state.draft.points.flatMap((point) =>
          requiredChannels(state)
            .filter(
              (channel) => pointChannelDone(point, channel) || (point.captured && !point.channels),
            )
            .map((channel) => ({ position: point.id, channel, reason })),
        )
        commit({ type: 'restored', captures: [], failures })
      })
  }
  const captureTask = (pointId?: string, onlyChannel?: SurveyChannel) => {
    const point = pointId
      ? (state.draft.points.find((candidate) => candidate.id === pointId) ?? null)
      : suggestedPoint(state)
    if (!point) return Promise.resolve()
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
    let progress = 0
    timer = setInterval(() => {
      progress = Math.min(95, progress + 4)
      commit({ type: 'captureProgress', progress })
    }, 150)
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
              progress: Math.max(
                progress,
                Math.min(99, Math.round(base + (value * 100) / pending.length)),
              ),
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
      })
    })
  }
  const loadDevicesTask = async () => {
    if (!providers?.listInputs && !providers?.permission) return
    commit({ type: 'devicesLoading' })
    commit({ type: 'permissionBusy' })
    try {
      const devices = providers.listInputs ? await providers.listInputs() : state.inputs
      const permission = providers.permission ? await providers.permission() : null
      const output = providers.defaultOutput
        ? await providers.defaultOutput().catch(() => null)
        : null
      commit({
        type: 'devicesLoaded',
        devices,
        outputUid: output?.uid ?? null,
        outputChannels: output?.outputChannels,
        permission: permission
          ? normalizePermission(permission.authorized ? 'authorized' : permission.status)
          : null,
      })
    } catch (error: unknown) {
      commit({ type: 'devicesFailed', message: measureErrorCopy(error) })
      commit({ type: 'permissionLoaded', status: 'unknown' })
    }
  }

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
    refineSurvey() {
      const draft = options.initialDraft
      if (!options.refine || !draft) return
      clearTimer()
      captures.clear()
      commit({
        type: 'refine',
        draft,
        profileId: options.refine.profileId,
        seatAnchor: options.refine.seatAnchor ?? null,
      })
      restoreCaptures()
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
    setInput(uid) {
      const device = state.inputs.find((candidate) => candidate.uid === uid)
      if (!device) return
      commit({
        type: 'setSetup',
        patch: {
          input: device.name,
          inputUid: device.uid,
          sampleRate: Math.round(device.nominalSampleRate),
          inputChannels: device.inputChannels,
        },
      })
    },
    async importMic(text, fileName) {
      if (!providers?.importMic) return false
      try {
        const mic = await providers.importMic(text, fileName)
        commit({ type: 'micImported', mic })
        return true
      } catch (error: unknown) {
        commit({ type: 'error', message: normalizeMeasureError(error).message })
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
      if (providers?.demo) {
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
        return
      }
      const draft = createDemoDraft(state.draft)
      const analysis = buildAnalysis(draft)
      commit({
        type: 'demoLoaded',
        draft,
        analysis,
        design: buildDesign(draft, analysis),
      })
    },
    exitSurvey(keepDraft) {
      clearTimer()
      if (state.busy === 'capture' || state.busy === 'level' || state.busy === 'verify') {
        void providers?.cancelCapture?.(state.draft).catch(() => undefined)
      }
      const refine = state.refine
      if (refine) {
        // The refine record owns the captures, so nothing is released. Keeping
        // the draft keeps the new spots for the next Refine.
        if (keepDraft) {
          saveRefineRecord(refine.profileId, {
            draft: state.draft,
            seatAnchor: state.seatAnchor ?? null,
          })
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
    toggleAnchor(id) {
      commit({ type: 'toggleAnchor', id })
    },
    testChirps() {
      commit({ type: 'testChirps' })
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
    },
    designCorrection() {
      if (!providers?.design) {
        return run('design')
      }
      const design = (): Promise<void> => {
        const draft = state.draft
        const analysis = state.analysis ?? buildAnalysis(draft)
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
    },
    togglePreview(active = true) {
      commit({
        type: 'error',
        message: active ? 'Preview only, not saved' : 'Preview stopped',
      })
    },
    saveProfile() {
      return saveWithProvider()
    },
    saveAndVerify() {
      // Apply saves, then verifies on the same step.
      if (!providers?.save) {
        commit({ type: 'saveProfile' })
        if (state.savedProfile) saveRoomProfile(state.savedProfile)
        void verifyRun()
        return
      }
      return (async () => {
        await saveWithProvider()
        if (!state.savedProfile) return
        await verifyRun()
      })()
    },
    verify: verifyRun,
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
          draft: state.draft,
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
