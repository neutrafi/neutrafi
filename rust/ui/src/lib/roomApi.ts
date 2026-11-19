/**
 * Room correction bridge for the Calibrate UI.
 *
 * In the Tauri desktop shell every function invokes the offline `nf-room`
 * commands added by `room_commands.rs`; in a plain browser (`npm run dev`,
 * Playwright) it returns deterministic mock data so the wizard stays usable.
 * The survey adapter (`createSurveyEngine`) keeps the mock in browser mode and
 * decorates it with real analysis/design/save hooks in Tauri mode.
 */
import { invoke } from '@tauri-apps/api/core'
import type { Profile, ResponsePoint } from '@/types'
import * as api from './api'
import { ApiError, isTauri } from './api'
import { defaultSettings } from './eq'
import { measurementClient, type MeasureLevelCheck } from './measureApi'
import { parseMicCalibration, type MicCalibration, type MicOrientation } from './micFile'
import { targetResponseDb, targetResponsePoints } from './target'
import {
  MIC_FILES,
  createDemoDraft,
  createMockSurveyEngine,
  curveDeviation,
  mockRoomCurve,
  type AnalysisResult,
  type CaptureSummary,
  type CorrectionDesign,
  type ImportedMicInfo,
  type LevelReading,
  type SavedRoomProfile,
  type SurveyCaptureOutcome,
  type SurveyDraft,
  type SurveyEngine,
  type SurveyEngineOptions,
  type SurveyPoint,
  type SurveyProviders,
  type SurveyRoomAnalysis,
  type SurveyRoomCaps,
  type SurveyRoomDesign,
  type SurveyVerificationOutcome,
} from './survey'

export type RoomPoint = ResponsePoint
export type RoomAnalysis = SurveyRoomAnalysis
export type RoomDesignResult = SurveyRoomDesign
export type RoomCaps = SurveyRoomCaps

export interface RoomSaveResult {
  profile: Profile
  roomProfilePath: string
  irPath: string
  sha256: string
  activated: boolean
}

export interface RoomMicSummary {
  model: string | null
  serial: string | null
  orientation: string | null
  sensFactorDb: number | null
  sensitivityDbfsAt94Db: number | null
  minHz: number
  maxHz: number
  pointCount: number
  points: RoomPoint[]
  correction: RoomPoint[]
  polarity: 'response' | 'correction'
}

export interface RoomCapsInput extends RoomCaps {
  maxBoostDb: number
  maxCutDb: number
}

export interface RoomDesignRequest {
  analysisId?: string
  magnitude?: RoomPoint[]
  target: { bassDb: number; tiltDbAt20k: number; trebleDb: number }
  caps?: Partial<RoomCaps>
}

export interface RoomSaveInput {
  name: string
  analysis: RoomAnalysis
  design: RoomDesignResult
  mic?: {
    model?: string
    serial?: string
    orientation?: string
    calibrationText?: string
  }
}

function normalizeRoomError(error: unknown): ApiError {
  if (error instanceof ApiError) return error
  if (typeof error === 'object' && error !== null) {
    const payload = error as { code?: unknown; message?: unknown; line?: unknown }
    return new ApiError({
      code: typeof payload.code === 'string' && payload.code ? payload.code : 'room.error',
      message:
        typeof payload.message === 'string' && payload.message ? payload.message : String(error),
      line: typeof payload.line === 'number' ? payload.line : undefined,
    })
  }
  return new ApiError({ code: 'room.error', message: String(error) })
}

async function invokeRoom<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args)
  } catch (error) {
    throw normalizeRoomError(error)
  }
}

function nextId(prefix: string): string {
  sequence += 1
  return `${prefix}-browser-${Date.now().toString(36)}-${sequence}`
}
let sequence = 0

function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer)
  let binary = ''
  const chunk = 0x8000
  for (let index = 0; index < bytes.length; index += chunk) {
    binary += String.fromCharCode(...bytes.subarray(index, index + chunk))
  }
  return btoa(binary)
}

function presetRt60(preset: string): number {
  if (preset.includes('large')) return 0.8
  if (preset.includes('bright')) return 0.55
  if (preset.includes('small')) return 0.25
  return 0.4
}

const browserAnalyses = new Map<string, RoomAnalysis>()
/** Most recent import, reused by the offline survey analysis step. */
let lastImportedAnalysis: RoomAnalysis | null = null

function browserAnalysis(
  kind: 'wav' | 'rew' | 'simulated' | 'measured',
  source: string,
  magnitude: RoomPoint[],
  sampleRate: number,
  options: { irAvailable?: boolean; rt60S?: number; directDelayMs?: number } = {},
): RoomAnalysis {
  const rt60S = options.rt60S ?? 0.31
  const directDelayMs = options.directDelayMs ?? 3.2
  const irAvailable = options.irAvailable ?? true
  const centers = [63, 125, 250, 500, 1000, 2000, 4000]
  const analysis: RoomAnalysis = {
    analysisId: nextId('analysis'),
    kind,
    source,
    sampleRate,
    directDelaySamples: irAvailable
      ? Number(((directDelayMs / 1000) * sampleRate).toFixed(3))
      : null,
    directDelayMs: irAvailable ? directDelayMs : null,
    direct: irAvailable
      ? {
          peakIndex: Math.round((directDelayMs / 1000) * sampleRate),
          delaySamples: (directDelayMs / 1000) * sampleRate,
          onsetIndex: Math.round((directDelayMs / 1000) * sampleRate),
          peakDb: -12,
        }
      : null,
    snrDb: irAvailable ? 42 : null,
    rt60: irAvailable ? { t20S: Number((rt60S * 1.02).toFixed(3)), t30S: rt60S, rt60S } : null,
    rt60Bands: irAvailable
      ? centers.map((centerHz, index) => {
          const value = rt60S * (0.82 + index * 0.05)
          return {
            centerHz,
            t20S: Number((value * 1.02).toFixed(3)),
            t30S: Number(value.toFixed(3)),
            rt60S: Number(value.toFixed(3)),
          }
        })
      : [],
    magnitude,
    modes: [
      { hz: 58, gainDb: 4.2, q: 5.2 },
      { hz: 92, gainDb: 3.1, q: 4.6 },
      { hz: 141, gainDb: 2.4, q: 6.8 },
    ],
    irAvailable,
    notes:
      kind === 'rew'
        ? [
            'Browser mock: REW text carries magnitude only; direct delay, RT60 and SNR are unavailable.',
          ]
        : kind === 'simulated'
          ? ['Browser mock of the synthetic shoebox simulation.']
          : kind === 'measured'
            ? ['Browser mock of the live capture average; the desktop app analyses the real IRs.']
            : ['Browser mock analysis; the desktop app uses nf-room for real files.'],
  }
  browserAnalyses.set(analysis.analysisId, analysis)
  return analysis
}

/** Import a WAV/REW file; reads the bytes in Tauri mode and mocks in browser mode. */
export async function roomImportIrFile(file: File): Promise<RoomAnalysis> {
  const kind = /\.wav$/i.test(file.name) ? 'wav' : 'rew'
  if (isTauri) {
    const buffer = await file.arrayBuffer()
    const analysis = await invokeRoom<RoomAnalysis>('room_import_ir', {
      path: null,
      bytes: arrayBufferToBase64(buffer),
      kind,
    })
    lastImportedAnalysis = analysis
    return analysis
  }
  // Browser mode never executes Rust; the import page's TS parser has already
  // validated the file and rendered its header summary, so this returns a
  // deterministic mock analysis for the same file name.
  const magnitude = mockRoomCurve('average')
  const analysis = browserAnalysis(kind, file.name, magnitude, 48_000, {
    irAvailable: kind === 'wav',
    rt60S: kind === 'wav' ? 0.31 : undefined,
  })
  lastImportedAnalysis = analysis
  return analysis
}

/** Simulate one of the synthetic shoebox presets. */
export async function roomSimulate(preset: string): Promise<RoomAnalysis> {
  if (isTauri) {
    return invokeRoom<RoomAnalysis>('room_simulate', { preset })
  }
  const magnitude = mockRoomCurve('average')
  return browserAnalysis('simulated', `Simulated: ${preset}`, magnitude, 48000, {
    rt60S: presetRt60(preset),
    directDelayMs: 3.2,
  })
}

export interface RoomCaptureInput {
  ir: number[]
  sampleRate: number
  label?: string
  pointId?: string
}

/**
 * Analyse the impulse responses captured at each listening position.
 *
 * Tauri runs the same `nf-room` analysis path as `room_import_ir` and averages
 * the smoothed magnitude; the browser mock returns deterministic curves so the
 * wizard and Playwright keep working without a microphone.
 */
export async function roomAnalyzeCaptures(captures: RoomCaptureInput[]): Promise<RoomAnalysis> {
  if (captures.length === 0) {
    throw new ApiError({
      code: 'room.analyze.empty',
      message: 'No measurement captures were provided.',
    })
  }
  if (isTauri) {
    const analysis = await invokeRoom<RoomAnalysis>('room_analyze_captures', { captures })
    lastImportedAnalysis = analysis
    return analysis
  }
  const sampleRate = captures[0].sampleRate || 48_000
  const verifying = captures.some((capture) => /verif/i.test(capture.label ?? ''))
  const magnitude = mockRoomCurve(verifying ? 'after' : 'average')
  const analysis = browserAnalysis(
    'measured',
    `Measured: ${captures.length} position${captures.length === 1 ? '' : 's'}`,
    magnitude,
    sampleRate,
    { rt60S: verifying ? 0.31 : 0.32 },
  )
  lastImportedAnalysis = analysis
  return analysis
}

function targetAtValues(
  hz: number,
  values: { bassDb: number; tiltDbAt20k: number; trebleDb: number },
): number {
  return targetResponseDb(hz, {
    bassDb: values.bassDb,
    tiltDb: values.tiltDbAt20k,
    trebleDb: values.trebleDb,
    earGainDb: 4,
  })
}

function averageInBand(
  points: RoomPoint[],
  deltas: number[],
  centerHz: number,
  halfWidth: number,
): number {
  let sum = 0
  let count = 0
  points.forEach((point, index) => {
    if (Math.abs(Math.log2(point.hz / centerHz)) <= halfWidth) {
      sum += deltas[index]
      count += 1
    }
  })
  return count > 0 ? sum / count : 0
}

function deviationFor(
  points: RoomPoint[],
  response: number[],
  target: number[],
): SurveyRoomDesign['deviationBefore'] {
  const difference = response.map((value, index) => value - target[index])
  const rms = (low: number, high: number) => {
    let sum = 0
    let count = 0
    points.forEach((point, index) => {
      if (point.hz >= low && point.hz <= high) {
        sum += difference[index] ** 2
        count += 1
      }
    })
    return count > 0 ? Math.sqrt(sum / count) : 0
  }
  return {
    rms20To200Db: rms(20, 200),
    rms200To10kDb: rms(200, 10_000),
    rms100To300Db: rms(100, 300),
    maxAbsDb: difference.reduce((peak, value) => Math.max(peak, Math.abs(value)), 0),
  }
}

function browserDesign(request: RoomDesignRequest): RoomDesignResult {
  const stored = request.analysisId ? browserAnalyses.get(request.analysisId) : undefined
  const points = stored?.magnitude ?? request.magnitude ?? []
  if (points.length < 8) {
    throw new ApiError({
      code: 'room.design',
      message: `Need at least 8 magnitude points (got ${points.length}).`,
    })
  }
  const caps: RoomCaps = {
    maxBoostDb: 6,
    maxCutDb: 12,
    maxBands: 16,
    minHz: 20,
    maxHz: 10_000,
    nullDepthDb: 6,
    nullWidthOctaves: 1 / 6,
    maxQ: 18,
    ...request.caps,
  }
  const target = points.map((point) => ({
    hz: point.hz,
    db: targetAtValues(point.hz, request.target),
  }))
  const deltas = points.map((point, index) => target[index].db - point.db)
  const candidates = [
    40, 50, 63, 80, 100, 125, 160, 200, 250, 315, 400, 500, 630, 800, 1000, 1250, 1600, 2000, 2500,
    3150, 4000, 5000, 6300, 8000,
  ]
    .filter((hz) => hz >= caps.minHz && hz <= caps.maxHz)
    .map((hz) => {
      const gain = Math.max(
        -caps.maxCutDb,
        Math.min(caps.maxBoostDb, averageInBand(points, deltas, hz, 1 / 3)),
      )
      return { hz, gainDb: gain, q: 1.4 }
    })
    .filter((band) => Math.abs(band.gainDb) >= 0.4)
    .sort((left, right) => Math.abs(right.gainDb) - Math.abs(left.gainDb))
    .slice(0, caps.maxBands)
    .sort((left, right) => left.hz - right.hz)

  const correction = points.map((point) => {
    let value = 0
    for (const band of candidates) {
      const octaves = Math.log2(point.hz / band.hz)
      const sigma = 0.5 / band.q
      value += band.gainDb * Math.exp(-(octaves * octaves) / (2 * sigma * sigma))
    }
    return Math.max(-caps.maxCutDb, Math.min(caps.maxBoostDb, value))
  })
  const measured = points.map((point) => point.db)
  const corrected = measured.map((value, index) => value + correction[index])
  const targetValues = target.map((point) => point.db)
  return {
    designId: nextId('design'),
    analysisId: stored?.analysisId ?? request.analysisId ?? '',
    sampleRate: stored?.sampleRate ?? 48_000,
    bands: candidates,
    preampDb: -Math.max(0, ...candidates.map((band) => band.gainDb)),
    measured: points,
    target,
    corrected: points.map((point, index) => ({ hz: point.hz, db: corrected[index] })),
    correction: points.map((point, index) => ({ hz: point.hz, db: correction[index] })),
    deviationBefore: deviationFor(points, measured, targetValues),
    deviationAfter: deviationFor(points, corrected, targetValues),
    caps,
    targetParams: request.target,
  }
}

/** Design an IIR correction from a cached analysis or explicit magnitude points. */
export async function roomDesign(request: RoomDesignRequest): Promise<RoomDesignResult> {
  if (isTauri) {
    return invokeRoom<RoomDesignResult>('room_design', {
      analysisId: request.analysisId ?? null,
      magnitude: request.magnitude ?? null,
      target: request.target,
      caps: request.caps ?? null,
    })
  }
  return browserDesign(request)
}

function slug(value: string): string {
  const base = value
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40)
  return base || 'room'
}

function dispatchProfilesChanged(): void {
  if (typeof window === 'undefined') return
  window.dispatchEvent(new Event('neutrafi:profiles-changed'))
}

function browserProfile(name: string, input: RoomSaveInput): Profile {
  const id = `room-${slug(name)}`
  const bands = input.design.bands.map((band) => ({
    enabled: true,
    kind: 'peaking' as const,
    frequencyHz: band.hz,
    gainDb: band.gainDb,
    q: band.q,
    channel: 'both' as const,
  }))
  return {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id,
    name,
    output: {
      platform: 'any',
      deviceUid: 'any',
      sampleRate: input.analysis.sampleRate,
      channelMap: ['L', 'R'],
    },
    correction: {
      mode: 'room',
      profileId: id,
      path: `room/${id}/profile.json`,
      sha256: 'a'.repeat(64),
      bands,
      preampDb: input.design.preampDb,
    },
    tone: {
      target: {
        preset: 'preference',
        params: input.design.targetParams,
        shape: { earGainDb: 4 },
      },
      userEq: defaultSettings(),
    },
    safety: {
      headroomDb: Math.max(0, -input.design.preampDb),
      autoGain: true,
      limiterCeilingDbfs: -0.3,
    },
    latencyMode: 'zeroLatency',
    provenance: [
      {
        source: `room/${id}/profile.json`,
        licence:
          input.analysis.kind === 'simulated'
            ? 'synthetic image-source simulation; no third-party data'
            : 'user-supplied measurement; source terms apply',
        retrievedAt: new Date().toISOString(),
        sha256: 'b'.repeat(64),
      },
    ],
  }
}

/** Persist the room profile + IR sidecar and create/activate the nf-profile. */
export async function roomSaveProfile(input: RoomSaveInput): Promise<RoomSaveResult> {
  if (isTauri) {
    const result = await invokeRoom<RoomSaveResult & { roomProfile?: unknown }>(
      'room_save_profile',
      {
        name: input.name,
        analysis: input.analysis,
        design: input.design,
        mic: input.mic ?? null,
      },
    )
    dispatchProfilesChanged()
    return result
  }
  const profile = browserProfile(input.name, input)
  const saved = await api.profileSave(profile)
  await api.profileActivate(saved.id)
  dispatchProfilesChanged()
  return {
    profile: saved,
    roomProfilePath: `room/${saved.id}/profile.json`,
    irPath: `room/${saved.id}/ir/impulse.wav`,
    sha256: 'c'.repeat(64),
    activated: true,
  }
}

/** Parse a microphone calibration file through nf-room in Tauri mode. */
export async function roomMicImport(text: string): Promise<RoomMicSummary> {
  if (isTauri) {
    return invokeRoom<RoomMicSummary>('room_mic_import', { text })
  }
  const parsed = parseMicCalibration(text, 'calibration.txt')
  if (!parsed.ok) {
    const first = parsed.errors[0]
    throw new ApiError({
      code: 'room.mic.line',
      message: first?.message ?? 'Calibration file could not be parsed.',
      line: first?.line,
    })
  }
  const calibration = parsed.calibration
  const reference = calibration.points.reduce((best, point) =>
    Math.abs(point.hz - 1000) < Math.abs(best.hz - 1000) ? point : best,
  )
  return {
    model: calibration.model,
    serial: calibration.serial,
    orientation: calibration.orientation === null ? null : String(calibration.orientation),
    sensFactorDb: null,
    sensitivityDbfsAt94Db: calibration.sensitivityDb,
    minHz: calibration.lowHz,
    maxHz: calibration.highHz,
    pointCount: calibration.pointCount,
    points: calibration.points.map((point) => ({ hz: point.hz, db: point.db })),
    correction: calibration.points.map((point) => ({
      hz: point.hz,
      db: -(point.db - reference.db),
    })),
    polarity: 'response',
  }
}

/** Adapt a `room_mic_import` summary to the existing MicrophonePage shape. */
export function micCalibrationFromSummary(
  summary: RoomMicSummary,
  fileName: string,
  raw: string,
): MicCalibration {
  const orientation: MicOrientation | null =
    summary.orientation === '0' || summary.orientation === '30' || summary.orientation === '90'
      ? (Number(summary.orientation) as MicOrientation)
      : null
  return {
    model: summary.model ?? fileName.replace(/\.[^.]+$/, '') ?? 'Imported microphone',
    serial: summary.serial,
    orientation,
    sensitivityDb: summary.sensitivityDbfsAt94Db ?? summary.sensFactorDb,
    rangeLabel: `${summary.minHz} – ${summary.maxHz} Hz`,
    lowHz: summary.minHz,
    highHz: summary.maxHz,
    pointCount: summary.pointCount,
    points: summary.points.map((point) => ({ hz: point.hz, db: point.db })),
    headerLines: [],
    polarity: 'measured',
    fileName,
    raw,
  }
}

function targetParamsFor(draft: SurveyDraft) {
  return {
    bassDb: draft.targetValues.bassDb,
    tiltDbAt20k: draft.targetValues.tiltDb,
    trebleDb: draft.targetValues.trebleDb,
  }
}

function capsFor(draft: SurveyDraft): RoomCaps {
  const settings = draft.correction
  return {
    maxBoostDb: Math.max(0, Math.min(6, Math.min(settings.boostLfDb, settings.boostHfDb))),
    maxCutDb: Math.max(0, Math.min(12, Math.abs(settings.cutDb))),
    maxBands: 16,
    minHz: 20,
    maxHz: 10_000,
    nullDepthDb: 6,
    nullWidthOctaves: 1 / 6,
    maxQ: 18,
  }
}

function adaptAnalysis(room: RoomAnalysis, draft: SurveyDraft): AnalysisResult {
  const measured = room.magnitude.map((point) => ({ hz: point.hz, db: point.db }))
  const target = measured.map((point) => ({
    hz: point.hz,
    db: targetResponseDb(point.hz, draft.targetValues),
  }))
  const active = draft.points.filter((point) => point.captured && point.active).length
  return {
    captured: draft.points.filter((point) => point.captured).length,
    excluded: draft.points.filter((point) => point.captured && !point.active).length,
    active,
    coverage: Math.min(0.94, 0.55 + active * 0.05),
    uncertaintyHighDb: 1.1,
    rt60S: room.rt60?.rt60S ?? 0.31,
    modes: room.modes.map((mode) => ({ hz: mode.hz, gainDb: mode.gainDb, q: mode.q })),
    measuredLeft: measured,
    measuredRight: measured,
    average: measured,
    target,
    overfitRisk: active < 3,
    room,
  }
}

function adaptDesign(room: RoomDesignResult, draft: SurveyDraft): CorrectionDesign {
  return {
    bands: room.bands.length,
    latencyMs: 2.1,
    safetyGainDb: Number(room.preampDb.toFixed(1)),
    maxBoostDb: Number(
      room.bands.reduce((peak, band) => Math.max(peak, band.gainDb), 0).toFixed(1),
    ),
    amount: draft.correction.amount,
    latency: 'minimum',
    abstainedHz: null,
    before: room.measured,
    after: room.corrected,
    target: room.target,
    room,
  }
}

async function designForRoom(room: RoomAnalysis, draft: SurveyDraft): Promise<RoomDesignResult> {
  return roomDesign({
    // Simulated and WAV analyses have an IR cache entry; REW text is
    // magnitude-only and must be designed from explicit points.
    analysisId: room.irAvailable ? room.analysisId : undefined,
    magnitude: room.irAvailable ? undefined : room.magnitude,
    target: targetParamsFor(draft),
    caps: capsFor(draft),
  })
}

function savedFromResult(
  result: RoomSaveResult,
  draft: SurveyDraft,
  analysis: AnalysisResult,
  design: CorrectionDesign,
): SavedRoomProfile {
  return {
    version: 1,
    name: draft.name.trim() || 'Room',
    points: analysis.room?.magnitude.length ?? analysis.captured,
    activePoints: analysis.active,
    verifiedAt: Date.now(),
    rmsDb: design.room?.deviationAfter.rms100To300Db ?? design.safetyGainDb,
    rt60S: analysis.rt60S,
    safetyGainDb: design.safetyGainDb,
    latencyMs: design.latencyMs,
    stale: false,
    profileId: result.profile.id,
    roomPath: result.roomProfilePath,
    analysisId: analysis.room?.analysisId,
    designId: design.room?.designId,
  }
}

function levelReadingFrom(check: MeasureLevelCheck): LevelReading {
  const noiseFloorDb = check.noiseFloorDbfs ?? -70
  const snrDb = check.snrDb ?? Math.max(0, check.rmsDbfs - noiseFloorDb)
  const base = {
    levelDb: check.rmsDbfs,
    noiseFloorDb,
    snrDb,
    driftMs: 0,
    clipping: check.clipped ? 'input clipped' : 'none',
  }
  if (check.clipped) {
    return {
      ...base,
      state: 'clipping',
      title: 'The input is clipping.',
      fix: 'Lower the interface gain by 6 dB and check again.',
    }
  }
  if (check.rmsDbfs < -40) {
    return {
      ...base,
      state: 'too-quiet',
      title: 'The mic hears almost nothing.',
      fix: 'Raise the interface gain or choose another input.',
    }
  }
  if (snrDb < 20) {
    return {
      ...base,
      state: 'noisy',
      title: 'Noise is too high for a clean sweep.',
      fix: 'Pause HVAC or close the window, then check again.',
    }
  }
  return {
    ...base,
    state: 'good',
    title: 'Room is quiet enough.',
    fix: 'Keep the mic where the seat is.',
  }
}

function loopbackChannelFor(draft: SurveyDraft): number | null {
  // A single-channel USB microphone has no electrical loopback on the input.
  if (draft.setup.timing !== 'loopback') return null
  return (draft.setup.inputChannels ?? 1) >= 2 ? 1 : null
}

function captureErrorMessage(done: { clipped: boolean; tooQuiet: boolean }): string | null {
  if (done.clipped) {
    return 'The capture clipped, so the impulse response was discarded. Lower the output level and retry this position.'
  }
  if (done.tooQuiet) {
    return 'The captured sweep was too quiet to trust. Raise the gain and retry this position.'
  }
  return null
}

/** Sweeps play one output channel; the UI chooses which speaker is measured. */
function outputChannelFor(draft: SurveyDraft): number {
  return draft.setup.channel === 'R' ? 1 : 0
}

async function capturePosition(
  draft: SurveyDraft,
  point: SurveyPoint,
  onLevel?: (levelDb: number) => void,
  onProgress?: (progress: number) => void,
  keepLiveProcessing = false,
): Promise<SurveyCaptureOutcome> {
  const done = await measurementClient.capture(
    {
      outputUid: draft.setup.outputUid,
      outputChannel: outputChannelFor(draft),
      inputUid: draft.setup.inputUid,
      inputChannel: 0,
      loopbackChannel: loopbackChannelFor(draft),
      sampleRate: draft.setup.sampleRate || 48_000,
      durationS: 5,
      levelDbfs: -20,
      repeats: 1,
      keepLiveProcessing,
    },
    {
      onLevel: (level) => onLevel?.(level.rmsDbfs),
      onProgress: (progress) => onProgress?.(progress.fraction),
    },
  )
  const take = done.takes[0]
  if (!take) {
    throw new ApiError({
      code: 'measure.no_signal',
      message: 'The measurement finished without a usable impulse response.',
    })
  }
  const failure = captureErrorMessage(done)
  if (failure) {
    throw new ApiError({
      code: done.clipped ? 'measure.clipped' : 'measure.too_quiet',
      message: failure,
    })
  }
  const directDelayMs = (take.directDelaySamples / done.sampleRate) * 1_000
  const label = point.note ?? `Point ${point.label}`
  const warnings = done.warnings ?? []
  const drift = done.driftPpm === null ? null : `${done.driftPpm.toFixed(1)} ppm`
  const message = [
    `Point ${point.label} accepted`,
    take.snrDb === null ? null : `${take.snrDb.toFixed(0)} dB SNR`,
    drift ? `drift ${drift}` : null,
    warnings.length > 0 ? `${warnings.length} warning${warnings.length === 1 ? '' : 's'}` : null,
  ]
    .filter(Boolean)
    .join(' · ')
  const summary: CaptureSummary = {
    pointId: point.id,
    accepted: true,
    message,
    sampleRate: done.sampleRate,
    directDelayMs,
    snrDb: take.snrDb,
    rt60S: take.rt60S,
    driftPpm: done.driftPpm,
    clipped: done.clipped,
    tooQuiet: done.tooQuiet,
    warnings,
  }
  return {
    capture: {
      pointId: point.id,
      label,
      sampleRate: done.sampleRate,
      ir: take.ir,
      directDelayMs,
      snrDb: take.snrDb,
      rt60S: take.rt60S,
    },
    summary,
    analysisHint: { directDelayMs, snrDb: take.snrDb, rt60S: take.rt60S },
  }
}

function verificationOutcome(
  after: { rms100To300Db: number },
  before: { rms100To300Db: number },
): 'pass' | 'marginal' | 'fail' {
  if (after.rms100To300Db <= 2.0 && after.rms100To300Db <= before.rms100To300Db) return 'pass'
  if (after.rms100To300Db <= 3.0 || after.rms100To300Db < before.rms100To300Db) return 'marginal'
  return 'fail'
}

function rowState(pass: boolean, marginal: boolean): 'pass' | 'marginal' | 'fail' {
  return pass ? 'pass' : marginal ? 'marginal' : 'fail'
}

async function verifyPosition(
  draft: SurveyDraft,
  design: CorrectionDesign | null,
): Promise<SurveyVerificationOutcome> {
  if (!design?.room) {
    throw new ApiError({
      code: 'room.verify.no_design',
      message: 'Design and save the correction before verifying it.',
    })
  }
  const seat = draft.points[0]
  const outcome = await capturePosition(draft, seat, undefined, undefined, true)
  if (!outcome.capture) {
    throw new ApiError({
      code: 'measure.no_signal',
      message: 'The verification sweep produced no impulse response.',
    })
  }
  const analysis = await roomAnalyzeCaptures([
    {
      ir: outcome.capture.ir,
      sampleRate: outcome.capture.sampleRate,
      label: `Verification · ${seat.note ?? `Point ${seat.label}`}`,
      pointId: seat.id,
    },
  ])
  const target =
    design.room.target.length > 0 ? design.room.target : targetResponsePoints(draft.targetValues)
  const before = design.room.deviationBefore
  const after = curveDeviation(analysis.magnitude, target)
  const predicted = design.room.deviationAfter
  const result = verificationOutcome(after, before)
  const measured = analysis.magnitude
  return {
    verification: {
      outcome: result,
      rmsBeforeDb: before.rms100To300Db,
      rmsAfterDb: after.rms100To300Db,
      spatialBeforeDb: before.rms200To10kDb,
      spatialAfterDb: after.rms200To10kDb,
      rt60S: analysis.rt60?.rt60S ?? 0.31,
      latencyMs: design.latencyMs,
      clipping: 'none',
      note:
        result === 'pass'
          ? `Measured with the saved correction active. 100–300 Hz deviation improved to ${after.rms100To300Db.toFixed(2)} dB (predicted ${predicted.rms100To300Db.toFixed(2)} dB).`
          : result === 'marginal'
            ? `Measured with the saved correction active. 100–300 Hz deviation is ${after.rms100To300Db.toFixed(2)} dB; the predicted ${predicted.rms100To300Db.toFixed(2)} dB was not fully reached. Check the mic position and room changes.`
            : `Measured with the saved correction active, but 100–300 Hz deviation is ${after.rms100To300Db.toFixed(2)} dB against ${before.rms100To300Db.toFixed(2)} dB before. Keep the previous filter and re-run the survey.`,
      rows: [
        {
          label: 'RMS 100–300 Hz',
          before: `${before.rms100To300Db.toFixed(2)} dB`,
          after: `${after.rms100To300Db.toFixed(2)} dB`,
          state: rowState(result === 'pass', result === 'marginal'),
        },
        {
          label: 'RMS 20–200 Hz',
          before: `${before.rms20To200Db.toFixed(2)} dB`,
          after: `${after.rms20To200Db.toFixed(2)} dB`,
          state: rowState(
            after.rms20To200Db <= before.rms20To200Db,
            after.rms20To200Db <= before.rms20To200Db * 1.25,
          ),
        },
        {
          label: 'RMS 200 Hz–10 kHz',
          before: `${before.rms200To10kDb.toFixed(2)} dB`,
          after: `${after.rms200To10kDb.toFixed(2)} dB`,
          state: rowState(
            after.rms200To10kDb <= before.rms200To10kDb,
            after.rms200To10kDb <= before.rms200To10kDb * 1.25,
          ),
        },
        {
          label: 'RT60',
          before: 'not corrected',
          after: `${(analysis.rt60?.rt60S ?? 0.31).toFixed(2)} s`,
          state: 'pass',
        },
        {
          label: 'Latency',
          before: `${design.latencyMs.toFixed(1)} ms`,
          after: `${design.latencyMs.toFixed(1)} ms`,
          state: 'pass',
        },
      ],
      curves: {
        before: design.room.measured.length > 0 ? design.room.measured : measured,
        after: measured,
        target,
      },
    },
  }
}

function importedMicFrom(summary: RoomMicSummary, fileName: string): ImportedMicInfo {
  const value = summary.orientation
  const orientation =
    value === '0' || value === '30' || value === '90' ? (Number(value) as 0 | 30 | 90) : null
  return {
    fileName,
    model: summary.model ?? fileName.replace(/\.[^.]+$/, ''),
    serial: summary.serial,
    orientation,
    pointCount: summary.pointCount,
    minHz: summary.minHz,
    maxHz: summary.maxHz,
  }
}

function micFor(draft: SurveyDraft, calibrationText: string | null): RoomSaveInput['mic'] {
  if (draft.micId === 'imported' && draft.importedMic && calibrationText) {
    return {
      model: draft.importedMic.model,
      serial: draft.importedMic.serial ?? undefined,
      orientation: String(draft.orientation),
      calibrationText,
    }
  }
  const mic = MIC_FILES.find((candidate) => candidate.id === draft.micId) ?? MIC_FILES[0]
  return {
    model: mic.model,
    serial: mic.serial ?? undefined,
    orientation: String(draft.orientation),
  }
}

/**
 * Engine used by the survey. Browser mode is the mock; Tauri mode wraps the
 * mock state machine with real `nf-room` analysis/design/save hooks.
 */
export function createSurveyEngine(options: SurveyEngineOptions = {}): SurveyEngine {
  // The room functions below choose Tauri commands or browser mocks at call
  // time, so the same survey adapter works on both sides of the bridge.
  let importedMicText: string | null = null
  const providers: SurveyProviders = {
    listInputs: () => measurementClient.listInputs(),
    permission: () => measurementClient.permission(),
    requestPermission: () => measurementClient.requestPermission(),
    defaultOutput: () => measurementClient.defaultOutput(),
    async levelCheck(draft, onLevel) {
      const check = await measurementClient.levelCheck(
        {
          outputUid: draft.setup.outputUid,
          outputChannel: outputChannelFor(draft),
          inputUid: draft.setup.inputUid,
          sampleRate: draft.setup.sampleRate || 48_000,
          levelDbfs: -20,
          burstS: 2,
        },
        { onLevel: (level) => onLevel?.(level.rmsDbfs) },
      )
      return levelReadingFrom(check)
    },
    capture: (draft, point, onLevel, onProgress) =>
      capturePosition(draft, point, onLevel, onProgress),
    cancelCapture: () => measurementClient.cancel(),
    verify: (draft, design) => verifyPosition(draft, design),
    async importMic(text, fileName) {
      importedMicText = text
      const summary = await roomMicImport(text)
      return importedMicFrom(summary, fileName)
    },
    async analyze(draft, captures) {
      if (captures.length > 0) {
        const analysis = await roomAnalyzeCaptures(
          captures.map((capture) => ({
            ir: capture.ir,
            sampleRate: capture.sampleRate,
            label: capture.label,
            pointId: capture.pointId,
          })),
        )
        return { analysis: adaptAnalysis(analysis, draft) }
      }
      const analysis = lastImportedAnalysis ?? (await roomSimulate('medium-room'))
      return { analysis: adaptAnalysis(analysis, draft) }
    },
    async design(draft, analysis) {
      const room = analysis.room ?? (await roomSimulate('medium-room'))
      const design = await designForRoom(room, draft)
      return adaptDesign(design, draft)
    },
    async demo(draft) {
      const demoDraft = createDemoDraft(draft)
      const analysis = await roomSimulate('medium-room')
      const design = await designForRoom(analysis, demoDraft)
      return {
        draft: demoDraft,
        analysis: adaptAnalysis(analysis, demoDraft),
        design: adaptDesign(design, demoDraft),
      }
    },
    async save({ draft, analysis, design }) {
      if (!analysis?.room || !design?.room) {
        throw new Error('Run analysis and design before saving a room profile.')
      }
      const result = await roomSaveProfile({
        name: draft.name.trim() || 'Room',
        analysis: analysis.room,
        design: design.room,
        mic: micFor(draft, importedMicText),
      })
      return savedFromResult(result, draft, analysis, design)
    },
  }
  return createMockSurveyEngine({ ...options, providers })
}
