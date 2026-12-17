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
import type { CustomCurve, Profile, ResponsePoint, RoomTarget } from '@/types'
import * as api from './api'
import { ApiError, isTauri } from './api'
import { interpolateDb, isValidCustomCurve } from './customCurve'
import { defaultSettings } from './eq'
import { deleteSurvey, restoreSurvey, saveMockCapture } from './capturePersistence'
import { followPhoneSweep } from './phoneSweep'
import {
  measurementClient,
  type MeasureBandSnr,
  type MeasureLevelCheck,
  type MeasureTake,
} from './measureApi'
import {
  micFileSha256,
  parseMicCalibration,
  type MicCalibration,
  type MicOrientation,
} from './micFile'
import { loadMicLibrary } from './micLibrary'
import { testLevelDbfs } from './levelPrompts'
import { roomTargetValues, targetResponseDb, targetResponsePoints } from './target'
import { saveRoomTargetAs } from './roomTargets'
import { STRENGTH_PRESETS, correctionRange } from './strength'
import {
  createDemoDraft,
  createMockSurveyEngine,
  curveDeviation,
  mockRoomCurve,
  mockSpotCurves,
  type AnalysisResult,
  type CaptureSummary,
  type CorrectionDesign,
  type ImportedMicInfo,
  type LevelReading,
  type SavedRoomProfile,
  type SurveyCapture,
  type SurveyCaptureOutcome,
  type SurveyChannel,
  type SurveyDraft,
  type SurveyEngine,
  type SurveyEngineOptions,
  type SurveyPoint,
  type SurveyProviders,
  type SurveyRoomAnalysis,
  type SurveyRoomCaps,
  type SurveyRoomBand,
  type SurveyRoomCaptureRef,
  type SurveyRoomChannelAnalysis,
  type SurveyRoomChannelSummary,
  type SurveySpotCurve,
  channelDelayFor,
  type SurveyRoomDesign,
  type SurveyVerificationOutcome,
} from './survey'

export type RoomPoint = ResponsePoint

/** Spatial convergence of the running average after the newest capture. */
export interface RoomConvergence {
  /** Number of spots measured (each spot may hold one capture per speaker). */
  spots: number
  /** RMS change in dB caused by the newest capture; null below two captures. */
  changeDb: number | null
  /** At least five captures and `changeDb` below 0.3 dB. */
  settled: boolean
  /** At least fifteen captures. */
  atCap: boolean
}

export type RoomAnalysis = SurveyRoomAnalysis & { convergence?: RoomConvergence | null }
export type RoomDesignResult = SurveyRoomDesign
export type RoomCaps = SurveyRoomCaps

/** A complete room target, matching `nf_target::room::RoomTarget` (T2). */
export type RoomTargetSpec = RoomTarget

/** Card group in the target library, matching `nf_target::room::CurveGroup`. */
export type RoomCurveGroup = 'research' | 'standards' | 'neutrafiMode' | 'addOn' | 'overlay'

/** One room target library card, matching `nf_target::room::CurveInfo`. */
export interface RoomCurveInfo {
  id: string
  name: string
  group: RoomCurveGroup
  description: string
  evidence: string
  bestFor: string
  watchOut: string
  pro: boolean
  default: boolean
}

export interface RoomSaveResult {
  profile: Profile
  roomProfilePath: string
  irPath: string
  /** One sidecar per position/channel when the survey stored captures. */
  irPaths?: string[]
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
  /** Lowercase hex SHA-256 of the calibration file text. */
  sha256: string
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
  /** Apply a gain-only trim to the louder channel (default false). */
  correctLevel?: boolean
  alignArrival?: boolean | null
  /** Room target library choice; absent designs toward the legacy `target` curve. */
  roomTarget?: RoomTargetSpec
  /** Fit the filters to the file's magnitude as a finished correction. */
  fitMagnitude?: boolean
  /** Which input channels the design uses. */
  channelSelection?: 'both' | 'left' | 'right'
}

export interface RoomSaveInput {
  name: string
  /** Refine: replace this existing room profile, keeping its id and name. */
  profileId?: string
  analysis: RoomAnalysis
  design: RoomDesignResult
  /** Make the profile active; false leaves the current active profile alone. */
  activate?: boolean
  /** Allow saving magnitude-only REW text without an IR sidecar. */
  allowMissingIr?: boolean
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
  options: {
    irAvailable?: boolean
    rt60S?: number
    directDelayMs?: number
    surveyId?: string
    captures?: SurveyRoomCaptureRef[]
    channels?: SurveyRoomChannelAnalysis | null
    convergence?: RoomConvergence | null
  } = {},
): RoomAnalysis {
  const rt60S = options.rt60S ?? 0.31
  const directDelayMs = options.directDelayMs ?? 3.2
  const irAvailable = options.irAvailable ?? true
  const centers = [63, 125, 250, 500, 1000, 2000, 4000]
  const analysis: RoomAnalysis = {
    analysisId: nextId('analysis'),
    surveyId: options.surveyId,
    captures: options.captures ?? [],
    channels: options.channels ?? null,
    convergence: options.convergence,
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

async function browserWavInfo(
  file: File,
): Promise<{ channels: number; sampleRate: number } | null> {
  if (!/\.wav$/i.test(file.name)) return null
  try {
    const view = new DataView(await file.arrayBuffer())
    if (view.byteLength < 44) return null
    const tag = (offset: number) => String.fromCharCode(...new Uint8Array(view.buffer, offset, 4))
    if (tag(0) !== 'RIFF' || tag(8) !== 'WAVE') return null
    let cursor = 12
    while (cursor + 24 <= view.byteLength) {
      const id = tag(cursor)
      const size = view.getUint32(cursor + 4, true)
      if (id === 'fmt ') {
        return {
          channels: view.getUint16(cursor + 10, true),
          sampleRate: view.getUint32(cursor + 12, true),
        }
      }
      cursor += 8 + size + (size % 2)
    }
  } catch {
    return null
  }
  return null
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
      name: file.name,
    })
    lastImportedAnalysis = analysis
    return analysis
  }
  // Browser mode never executes Rust; the import page's TS parser has already
  // validated the file and rendered its header summary, so this returns a
  // deterministic mock analysis for the same file name.
  const info = await browserWavInfo(file)
  const magnitude = mockRoomCurve('average')
  const channels =
    info?.channels === 2
      ? {
          left: {
            channel: 'left',
            magnitude: mockRoomCurve('measured-left'),
            levelDb: null,
            directDelayMs: null,
            snrDb: 42,
            rt60S: 0.31,
            points: 1,
          },
          right: {
            channel: 'right',
            magnitude: mockRoomCurve('measured-right'),
            levelDb: null,
            directDelayMs: null,
            snrDb: 42,
            rt60S: 0.31,
            points: 1,
          },
          levelMatchDb: null,
          delayMatchMs: null,
          positions: 1,
        }
      : null
  const analysis = browserAnalysis(kind, file.name, magnitude, info?.sampleRate ?? 48_000, {
    irAvailable: kind === 'wav',
    rt60S: kind === 'wav' ? 0.31 : undefined,
    channels,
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

export interface RoomAnalyzeInput {
  surveyId: string
  /** Opaque handles from the desktop capture store. */
  handles: string[]
  /** Browser mock only: draw the corrected-path curve for verification. */
  purpose?: 'verify'
}

function mockHandleParts(handle: string): { pointId: string; channel: SurveyChannel } {
  const parts = handle.split('/')
  const channel = parts[parts.length - 1]
  return {
    pointId: parts.length >= 2 ? parts[parts.length - 2] : handle,
    channel: channel === 'left' || channel === 'right' || channel === 'both' ? channel : 'both',
  }
}

function mockChannelSummary(
  channel: 'left' | 'right',
  handles: string[],
  verify = false,
): SurveyRoomChannelSummary {
  const curve = mockRoomCurve(
    verify ? 'after' : channel === 'left' ? 'measured-left' : 'measured-right',
  )
  const pointIds = [...new Set(handles.map((handle) => mockHandleParts(handle).pointId))]
  return {
    channel,
    magnitude: curve,
    levelDb: channel === 'left' ? -18.4 : -24.2,
    directDelayMs: channel === 'left' ? 3.2 : 3.4,
    snrDb: 44,
    rt60S: 0.32,
    points: Math.max(1, pointIds.length),
    spots: mockSpotCurves(pointIds),
  }
}

/**
 * Analyse the captures referenced by handles.
 *
 * Tauri resolves the IRs from the desktop capture store, so the payload is
 * tiny; the browser mock returns deterministic per-channel curves so the
 * wizard and Playwright keep working without a microphone.
 */
export async function roomAnalyzeCaptures(input: RoomAnalyzeInput): Promise<RoomAnalysis> {
  if (input.handles.length === 0) {
    throw new ApiError({
      code: 'room.analyze.empty',
      message: 'No measurement captures were provided.',
    })
  }
  if (isTauri) {
    const analysis = await invokeRoom<RoomAnalysis>('room_analyze_captures', {
      surveyId: input.surveyId,
      handles: input.handles,
    })
    lastImportedAnalysis = analysis
    return analysis
  }
  const parsed = input.handles.map(mockHandleParts)
  const verifying = input.purpose === 'verify'
  const leftHandles = input.handles.filter((handle) => {
    const { channel } = mockHandleParts(handle)
    return channel === 'left' || channel === 'both'
  })
  const rightHandles = input.handles.filter((handle) => {
    const { channel } = mockHandleParts(handle)
    return channel === 'right' || channel === 'both'
  })
  const bothOnly = parsed.every(({ channel }) => channel === 'both')
  const leftBase =
    leftHandles.length > 0 ? mockChannelSummary('left', leftHandles, verifying) : null
  const left = bothOnly && leftBase ? { ...leftBase, channel: 'summed' } : leftBase
  const right =
    bothOnly && left
      ? { ...left }
      : rightHandles.length > 0
        ? mockChannelSummary('right', rightHandles, verifying)
        : null
  const magnitude =
    left && right
      ? left.magnitude.map((point, index) => ({
          hz: point.hz,
          db: (point.db + right.magnitude[index].db) / 2,
        }))
      : (left?.magnitude ?? right?.magnitude ?? mockRoomCurve(verifying ? 'after' : 'average'))
  const channels: SurveyRoomChannelAnalysis = {
    left,
    right,
    levelMatchDb: !bothOnly && left && right ? (left.levelDb ?? 0) - (right.levelDb ?? 0) : null,
    delayMatchMs:
      !bothOnly && left && right ? (left.directDelayMs ?? 0) - (right.directDelayMs ?? 0) : null,
    positions: Math.max(1, new Set(parsed.map((part) => part.pointId)).size),
  }
  const captures: SurveyRoomCaptureRef[] = parsed.map(({ pointId, channel }) => ({
    handle: `${input.surveyId}/${pointId}/${channel}`,
    pointId,
    label: `Point ${pointId.replace(/^p/, '')}`,
    channel,
    sampleRate: 48_000,
    directDelayMs: channel === 'right' ? 3.4 : 3.2,
    snrDb: 44,
    rt60S: 0.32,
    levelDb: channel === 'right' ? -24.2 : -18.4,
    clipped: false,
    driftPpm: 2.4,
    driftWarning: null,
  }))
  // The desktop computes convergence from the real capture curves; the mock
  // mirrors its shape from the spot count (MIN_SPOTS 5, settle 0.3 dB,
  // MAX_SPOTS 15 in `nf-room`). Each speaker is captured separately at a spot.
  const spots = new Set(input.handles.map((handle) => mockHandleParts(handle).pointId)).size
  const changeDb = spots < 2 ? null : 1.5 / spots
  const convergence: RoomConvergence = {
    spots,
    changeDb,
    settled: spots >= 5 && changeDb !== null && changeDb < 0.3,
    atCap: spots >= 15,
  }
  const analysis = browserAnalysis(
    'measured',
    `Measured: ${channels.positions} position${channels.positions === 1 ? '' : 's'}`,
    magnitude,
    48_000,
    {
      rt60S: verifying ? 0.31 : 0.32,
      surveyId: input.surveyId,
      captures,
      channels,
      convergence,
    },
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
    earGainDb: 0,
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

interface BrowserChannelDesign {
  channel: 'left' | 'right' | 'both'
  bands: SurveyRoomBand[]
  measured: RoomPoint[]
  target: RoomPoint[]
  corrected: RoomPoint[]
  correction: RoomPoint[]
  deviationBefore: SurveyRoomDesign['deviationBefore']
  deviationAfter: SurveyRoomDesign['deviationAfter']
  gainTrimDb: number
  preampDb: number
}

function browserChannelDesign(
  points: RoomPoint[],
  request: RoomDesignRequest,
  caps: RoomCaps,
  channel: 'left' | 'right' | 'both',
  gainTrimDb: number,
  fit = false,
): BrowserChannelDesign {
  const target = points.map((point) => ({
    hz: point.hz,
    db: fit ? point.db : targetAtValues(point.hz, request.target),
  }))
  const amount = caps.amount ?? 1
  const measured = points.map((point) => (fit ? 0 : point.db))
  const deltas = points.map((_, index) => amount * (target[index].db - measured[index]))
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
      return {
        hz,
        gainDb: gain,
        q: 1.4,
        kind: 'peaking',
        channel,
      } satisfies SurveyRoomBand
    })
    .filter((band) => Math.abs(band.gainDb) >= 0.4)
    .sort((left, right) => Math.abs(right.gainDb) - Math.abs(left.gainDb))
    .slice(0, caps.maxBands)
    .sort((left, right) => left.hz - right.hz)

  const correction = points.map((point) => {
    let value = gainTrimDb
    for (const band of candidates) {
      const octaves = Math.log2(point.hz / band.hz)
      const sigma = 0.5 / band.q
      value += band.gainDb * Math.exp(-(octaves * octaves) / (2 * sigma * sigma))
    }
    return Math.max(-caps.maxCutDb, Math.min(caps.maxBoostDb, value))
  })
  if (Math.abs(gainTrimDb) > 1e-9) {
    // A low shelf at 20 Hz is a broadband gain for the audio band.
    candidates.push({
      hz: 20,
      gainDb: gainTrimDb,
      q: 0.7,
      kind: 'lowShelf',
      channel,
    })
  }
  const corrected = measured.map((value, index) => value + correction[index])
  const targetValues = target.map((point) => point.db)
  return {
    channel,
    bands: candidates,
    measured: points.map((point, index) => ({ hz: point.hz, db: measured[index] })),
    target,
    corrected: points.map((point, index) => ({ hz: point.hz, db: corrected[index] })),
    correction: points.map((point, index) => ({ hz: point.hz, db: correction[index] })),
    deviationBefore: deviationFor(points, measured, targetValues),
    deviationAfter: deviationFor(points, corrected, targetValues),
    gainTrimDb,
    preampDb: -Math.max(0, ...candidates.map((band) => band.gainDb)),
  }
}

function maxFitError(target: RoomPoint[], corrected: RoomPoint[]): number {
  let worst = 0
  target.forEach((point, index) => {
    if (point.hz >= 20 && point.hz <= 10_000) {
      worst = Math.max(worst, Math.abs(point.db - (corrected[index]?.db ?? 0)))
    }
  })
  return worst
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
  const fit = request.fitMagnitude === true
  const channels = stored?.channels
  const bothOnly = stored?.captures?.length
    ? stored.captures.every((capture) => capture.channel === 'both')
    : false
  if (channels?.left && channels.right && !bothOnly) {
    const selection = request.channelSelection
    if (selection === 'left' || selection === 'right') {
      const source = selection === 'left' ? channels.left : channels.right
      const single = browserChannelDesign(source.magnitude, request, caps, selection, 0, fit)
      return {
        channelDelayMs: { left: 0, right: 0 },
        designId: nextId('design'),
        analysisId: stored?.analysisId ?? request.analysisId ?? '',
        sampleRate: stored?.sampleRate ?? 48_000,
        bands: single.bands,
        preampDb: single.preampDb,
        measured: single.measured,
        target: single.target,
        corrected: single.corrected,
        correction: single.correction,
        deviationBefore: single.deviationBefore,
        deviationAfter: single.deviationAfter,
        caps,
        targetParams: request.target,
        roomTarget: request.roomTarget ?? null,
        channels: null,
        fitMaxErrorDb: fit ? maxFitError(single.target, single.corrected) : null,
      }
    }
    const perChannelCaps: RoomCaps = {
      ...caps,
      maxBands: Math.max(1, Math.floor(caps.maxBands / 2) - (request.correctLevel ? 1 : 0)),
    }
    const levelMatch = channels.levelMatchDb ?? 0
    const trimLeft = request.correctLevel && levelMatch > 0 ? -levelMatch : 0
    const trimRight = request.correctLevel && levelMatch < 0 ? levelMatch : 0
    const left = browserChannelDesign(
      channels.left.magnitude,
      request,
      perChannelCaps,
      'left',
      trimLeft,
      fit,
    )
    const right = browserChannelDesign(
      channels.right.magnitude,
      request,
      perChannelCaps,
      'right',
      trimRight,
      fit,
    )
    const average = (key: 'measured' | 'corrected' | 'correction' | 'target') =>
      left[key].map((point, index) => ({
        hz: point.hz,
        db: (point.db + right[key][index].db) / 2,
      }))
    const measured = average('measured')
    const corrected = average('corrected')
    const correction = average('correction')
    const target = average('target')
    return {
      channelDelayMs: channelDelayFor(channels.delayMatchMs, request.alignArrival ?? null),
      designId: nextId('design'),
      analysisId: stored?.analysisId ?? request.analysisId ?? '',
      sampleRate: stored?.sampleRate ?? 48_000,
      bands: [...left.bands, ...right.bands],
      preampDb: Math.min(left.preampDb, right.preampDb),
      measured,
      target,
      corrected,
      correction,
      deviationBefore: deviationFor(
        measured,
        measured.map((point) => point.db),
        target.map((point) => point.db),
      ),
      deviationAfter: deviationFor(
        measured,
        corrected.map((point) => point.db),
        target.map((point) => point.db),
      ),
      caps,
      targetParams: request.target,
      roomTarget: request.roomTarget ?? null,
      channels: {
        left: {
          channel: 'left',
          bands: left.bands,
          measured: left.measured,
          target: left.target,
          corrected: left.corrected,
          correction: left.correction,
          deviationBefore: left.deviationBefore,
          deviationAfter: left.deviationAfter,
          gainTrimDb: left.gainTrimDb,
          levelDb: channels.left.levelDb,
          directDelayMs: channels.left.directDelayMs,
        },
        right: {
          channel: 'right',
          bands: right.bands,
          measured: right.measured,
          target: right.target,
          corrected: right.corrected,
          correction: right.correction,
          deviationBefore: right.deviationBefore,
          deviationAfter: right.deviationAfter,
          gainTrimDb: right.gainTrimDb,
          levelDb: channels.right.levelDb,
          directDelayMs: channels.right.directDelayMs,
        },
        levelMatchDb: channels.levelMatchDb,
        delayMatchMs: channels.delayMatchMs,
      },
      fitMaxErrorDb: fit
        ? Math.max(
            maxFitError(left.target, left.corrected),
            maxFitError(right.target, right.corrected),
          )
        : null,
    }
  }
  const singleChannel =
    request.channelSelection === 'left'
      ? 'left'
      : request.channelSelection === 'right'
        ? 'right'
        : 'both'
  const single = browserChannelDesign(points, request, caps, singleChannel, 0, fit)
  return {
    channelDelayMs: { left: 0, right: 0 },
    designId: nextId('design'),
    analysisId: stored?.analysisId ?? request.analysisId ?? '',
    sampleRate: stored?.sampleRate ?? 48_000,
    bands: single.bands,
    preampDb: single.preampDb,
    measured: single.measured,
    target: single.target,
    corrected: single.corrected,
    correction: single.correction,
    deviationBefore: single.deviationBefore,
    deviationAfter: single.deviationAfter,
    caps,
    targetParams: request.target,
    roomTarget: request.roomTarget ?? null,
    channels: null,
    fitMaxErrorDb: fit ? maxFitError(single.target, single.corrected) : null,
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
      correctLevel: request.correctLevel ?? false,
      alignArrival: request.alignArrival ?? null,
      roomTarget: request.roomTarget ?? null,
      fitMagnitude: request.fitMagnitude ?? null,
      channelSelection: request.channelSelection ?? null,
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

function browserProfile(name: string, input: RoomSaveInput, id = `room-${slug(name)}`): Profile {
  const bands = input.design.bands.map((band) => ({
    enabled: true,
    kind: (band.kind ?? 'peaking') as 'peaking' | 'lowShelf' | 'highShelf',
    frequencyHz: band.hz,
    gainDb: band.gainDb,
    q: band.q,
    channel: band.channel ?? ('both' as const),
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
      channelDelayMs: input.design.channelDelayMs,
    },
    tone: {
      target: {
        preset: 'preference',
        params: input.design.targetParams,
        shape: { earGainDb: 0 },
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
        profileId: input.profileId ?? null,
        activate: input.activate ?? null,
        allowMissingIr: input.allowMissingIr ?? null,
      },
    )
    dispatchProfilesChanged()
    return result
  }
  let profile = browserProfile(input.name, input)
  if (input.profileId) {
    const replaced = await api.profileGet(input.profileId).catch(() => null)
    if (replaced?.correction.mode !== 'room') {
      throw new ApiError({
        code: 'room.save.unknown_profile',
        message: `no room profile with id ${input.profileId}`,
      })
    }
    const next = browserProfile(replaced.name, input, replaced.id)
    profile = {
      ...next,
      output: replaced.output,
      correction: { ...next.correction, savedTargets: replaced.correction.savedTargets },
    } as Profile
  }
  const saved = await api.profileSave(profile)
  const activate = input.activate !== false
  if (activate) await api.profileActivate(saved.id)
  dispatchProfilesChanged()
  return {
    profile: saved,
    roomProfilePath: `room/${saved.id}/profile.json`,
    irPath: `room/${saved.id}/ir/impulse.wav`,
    irPaths: [`room/${saved.id}/ir/impulse.wav`],
    sha256: 'c'.repeat(64),
    activated: activate,
  }
}

/** Write the saved profile's filters as CamillaDSP YAML. */
export async function roomExportCamillaFile(profileId: string, path: string): Promise<void> {
  if (!isTauri)
    throw new ApiError({ code: 'room.export.desktop', message: 'Export needs the desktop app.' })
  return invokeRoom<void>('room_export_camilla', { profileId, path })
}

/** Write the saved profile's filters as a 32-bit float WAV at `sampleRate`. */
export async function roomExportWavFile(
  profileId: string,
  sampleRate: number,
  path: string,
): Promise<void> {
  if (!isTauri)
    throw new ApiError({ code: 'room.export.desktop', message: 'Export needs the desktop app.' })
  return invokeRoom<void>('room_export_wav', { profileId, sampleRate, path })
}

/** Gentle downward tilt with 0 dB at 1 kHz: the browser mock's target curve. */
function mockTargetTilt(hz: number): number {
  return -Math.log2(hz / 1000)
}

const browserTargetCatalog: RoomCurveInfo[] = [
  {
    id: 'livingRoomWarm',
    name: 'Living-room warm',
    group: 'research',
    description: 'Based on Harman in-room preference research (Olive, Welti & McMullin, AES 2013).',
    evidence: 'Blind listening test',
    bestFor: 'Most music and films at home. The Neutrafi default.',
    watchOut: 'Listeners in the study differed by up to 17 dB in preferred bass.',
    pro: false,
    default: true,
  },
  {
    id: 'studioFlat',
    name: 'Studio flat',
    group: 'standards',
    description: 'Flat in-room response, the near-field studio convention.',
    evidence: 'Standard practice',
    bestFor: 'Desk monitors closer than about 1.2 m, and treated rooms.',
    watchOut: 'In normal rooms listeners rate flat as thin and bright.',
    pro: false,
    default: false,
  },
  {
    id: 'night',
    name: 'Night',
    group: 'addOn',
    description: 'Adds bass and a touch of treble as volume drops.',
    evidence: 'Add-on · dynamic',
    bestFor: 'Late night and low volume.',
    watchOut: 'It fades out as you turn up.',
    pro: false,
    default: false,
  },
]

/** Every room target card, add-on and overlay, in display order. */
export async function roomTargetCatalog(): Promise<RoomCurveInfo[]> {
  if (isTauri) {
    return invokeRoom<RoomCurveInfo[]>('room_target_catalog')
  }
  return browserTargetCatalog.map((entry) => ({ ...entry }))
}

/** The room target response in dB on 96 log-spaced points from 20 Hz to 20 kHz. */
export async function roomTargetCurve(target: RoomTargetSpec): Promise<RoomPoint[]> {
  if (isTauri) {
    return invokeRoom<RoomPoint[]>('room_target_curve', { roomTarget: target })
  }
  // Browser mock: the custom curve, or a gentle downward tilt with 0 dB at 1 kHz.
  const custom = target.custom
  return Array.from({ length: 96 }, (_, index) => {
    const hz = 20 * 1000 ** (index / 95)
    return { hz, db: custom ? interpolateDb(custom.points, hz) : mockTargetTilt(hz) }
  })
}

/** Browser mock of `parse_curve_text`: `frequency gain` lines, comments, one header. */
function browserParseCurve(text: string): CustomCurve {
  const fail = (message: string, line?: number): never => {
    throw new ApiError({ code: 'room.target.curve', message, line })
  }
  const points: { hz: number; db: number }[] = []
  let headerSeen = false
  text.split(/\r?\n/).forEach((raw, index) => {
    const line = raw.trim().replace(/^\uFEFF/, '')
    if (line === '' || /^(\*|#|;|\/\/|")/.test(line)) return
    const fields = line.includes(';')
      ? line.split(';').map((field) => field.trim().replace(',', '.'))
      : line.split(/[\s,]+/)
    const [hz, db] = fields.filter((field) => field !== '').map(Number)
    if (Number.isFinite(hz) && Number.isFinite(db)) {
      points.push({ hz, db })
    } else if (points.length === 0 && !headerSeen) {
      headerSeen = true
    } else {
      fail(`line ${index + 1} is not a frequency and gain pair: "${line}"`, index + 1)
    }
  })
  if (points.length < 2) fail(`a custom curve needs at least 2 points (got ${points.length})`)
  points.sort((a, b) => a.hz - b.hz)
  const offset = interpolateDb(points, 1000)
  const curve = { points: points.map((point) => ({ hz: point.hz, db: point.db - offset })) }
  if (!isValidCustomCurve(curve)) fail('points must be inside 10 Hz-24 kHz and ±30 dB, once each')
  return curve
}

/** Parse a REW house curve or CSV file into a custom curve, 0 dB at 1 kHz. */
export async function roomTargetParseCurve(text: string): Promise<CustomCurve> {
  if (isTauri) {
    return invokeRoom<CustomCurve>('room_target_parse_curve', { text })
  }
  return browserParseCurve(text)
}

/** A custom curve as REW house-curve text. */
export async function roomTargetExportCurve(curve: CustomCurve): Promise<string> {
  if (isTauri) {
    return invokeRoom<string>('room_target_export_curve', { curve })
  }
  return [
    '* Neutrafi custom target, 0 dB at 1 kHz',
    ...curve.points.map((point) => `${point.hz.toFixed(3)} ${point.db.toFixed(3)}`),
    '',
  ].join('\n')
}

function browserRedesign(profileId: string, roomTarget: RoomTargetSpec): RoomDesignResult {
  const measured = mockRoomCurve('average')
  const target = measured.map((point) => ({ hz: point.hz, db: mockTargetTilt(point.hz) }))
  const correction = measured.map((point, index) =>
    Math.max(-12, Math.min(6, target[index].db - point.db)),
  )
  const corrected = measured.map((point, index) => ({
    hz: point.hz,
    db: point.db + correction[index],
  }))
  return {
    designId: nextId('design'),
    analysisId: profileId,
    sampleRate: 48_000,
    bands: [],
    preampDb: 0,
    measured,
    target,
    corrected,
    correction: measured.map((point, index) => ({ hz: point.hz, db: correction[index] })),
    deviationBefore: deviationFor(
      measured,
      measured.map((point) => point.db),
      target.map((point) => point.db),
    ),
    deviationAfter: deviationFor(
      measured,
      corrected.map((point) => point.db),
      target.map((point) => point.db),
    ),
    caps: {
      maxBoostDb: 6,
      maxCutDb: 12,
      maxBands: 16,
      minHz: 20,
      maxHz: 10_000,
      nullDepthDb: 6,
      nullWidthOctaves: 1 / 6,
      maxQ: 18,
      amount: 1,
    },
    targetParams: { bassDb: 0, tiltDbAt20k: 0, trebleDb: 0 },
    channels: null,
    channelDelayMs: { left: 0, right: 0 },
    roomTarget,
    correctLevel: false,
  }
}

/**
 * Re-design a saved room profile toward another room target from its stored
 * measurements. Nothing is written; the UI shows the result to compare.
 */
export async function roomRedesign(
  profileId: string,
  roomTarget: RoomTargetSpec,
): Promise<RoomDesignResult> {
  if (isTauri) {
    return invokeRoom<RoomDesignResult>('room_redesign', { profileId, roomTarget })
  }
  return browserRedesign(profileId, roomTarget)
}

/**
 * Re-design toward `roomTarget`, save the new filters into the room and
 * speaker profiles, and apply them when this profile is active.
 */
export async function roomApplyTarget(
  profileId: string,
  roomTarget: RoomTargetSpec,
): Promise<Profile> {
  if (isTauri) {
    return invokeRoom<Profile>('room_apply_target', { profileId, roomTarget })
  }
  // Browser mock: a profile in the mock store keeps its name and filters.
  const stored = await api.profileGet(profileId).catch(() => null)
  if (stored?.correction.mode === 'room') {
    return api.profileSave({ ...stored, correction: { ...stored.correction, target: roomTarget } })
  }
  const design = browserRedesign(profileId, roomTarget)
  const saved = browserProfile('Room', {
    name: 'Room',
    analysis: browserAnalysis('simulated', 'Browser mock of a saved room', design.measured, 48_000),
    design,
  })
  if (saved.correction.mode === 'room') {
    saved.id = profileId
    saved.correction.profileId = profileId
    saved.correction.target = roomTarget
  }
  return saved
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
    sha256: await micFileSha256(text),
  }
}

/** A phone mic calibration computed against a calibrated reference mic. */
export interface PhoneTransferResult {
  fileText: string
  points: Array<{ hz: number; db: number }>
  spreadDb: number
  repeatDb: number
  takes: number
}

/** Calibrate a phone mic from take pairs stored in one survey (desktop only). */
export async function roomPhoneTransfer(request: {
  surveyId: string
  referenceHandles: string[]
  phoneHandles: string[]
  referenceMicText?: string | null
  phoneName: string
}): Promise<PhoneTransferResult> {
  if (!isTauri) {
    throw new ApiError({
      code: 'room.phone_transfer.desktop',
      message: 'Calibrating a phone needs the desktop app.',
    })
  }
  return invokeRoom<PhoneTransferResult>('room_phone_transfer', { request })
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
  const range = correctionRange(draft)
  return {
    maxBoostDb: Math.max(0, Math.min(6, Math.min(settings.boostLfDb, settings.boostHfDb))),
    maxCutDb: Math.max(0, Math.min(12, Math.abs(settings.cutDb))),
    maxBands: STRENGTH_PRESETS[settings.strength].maxBands,
    // The designer takes a share of 0.1–1; 0% plays as bypass at the stage.
    amount: Math.max(0.1, Math.min(1, settings.amount / 100)),
    minHz: range.minHz,
    maxHz: range.maxHz,
    nullDepthDb: 6,
    nullWidthOctaves: 1 / 6,
    maxQ: 18,
  }
}

/** Each spot's curve with left and right averaged, matched by position. */
export function mergeSpotChannels(
  left: SurveySpotCurve[] = [],
  right: SurveySpotCurve[] = [],
): SurveySpotCurve[] {
  const byId = new Map<string, ResponsePoint[][]>()
  for (const spot of [...left, ...right]) {
    byId.set(spot.pointId, [...(byId.get(spot.pointId) ?? []), spot.magnitude])
  }
  return [...byId].map(([pointId, curves]) => ({
    pointId,
    magnitude: curves[0].map((point, index) => ({
      hz: point.hz,
      db: curves.reduce((sum, curve) => sum + (curve[index]?.db ?? point.db), 0) / curves.length,
    })),
  }))
}

export function adaptAnalysis(room: RoomAnalysis, draft: SurveyDraft): AnalysisResult {
  const measured = room.magnitude.map((point) => ({ hz: point.hz, db: point.db }))
  const left = room.channels?.left?.magnitude ?? measured
  const right = room.channels?.right?.magnitude ?? measured
  const target = measured.map((point) => ({
    hz: point.hz,
    db: targetResponseDb(point.hz, roomTargetValues(draft.targetValues)),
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
    measuredLeft: left,
    measuredRight: right,
    spots: mergeSpotChannels(room.channels?.left?.spots, room.channels?.right?.spots),
    average: measured,
    target,
    overfitRisk: active < 3,
    levelMatchDb: room.channels?.levelMatchDb ?? null,
    delayMatchMs: room.channels?.delayMatchMs ?? null,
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
    correctLevel: draft.correction.matchLevel,
    alignArrival: draft.correction.alignArrival,
    roomTarget: draft.roomTarget,
  })
}

/**
 * A custom target named in the survey joins the saved room profile's saved
 * targets. It never fails the save: on any problem the profile is returned as is.
 */
export async function keepSurveyCustomTarget(
  profile: Profile,
  draft: SurveyDraft,
): Promise<Profile> {
  if (profile.correction.mode !== 'room') return profile
  let list = profile.correction.savedTargets ?? []
  let changed = false
  for (const entry of draft.savedTargets ?? []) {
    const result = saveRoomTargetAs(list, entry.name, entry.target)
    if (result.ok && result.list !== list) {
      list = result.list
      changed = true
    }
  }
  const name = draft.customTargetName?.trim()
  if (name && draft.roomTarget.custom) {
    const result = saveRoomTargetAs(list, name, draft.roomTarget)
    if (result.ok) {
      list = result.list
      changed = true
    }
  }
  if (!changed) return profile
  try {
    return await api.profileSave({
      ...profile,
      correction: { ...profile.correction, savedTargets: list },
    })
  } catch {
    return profile
  }
}

function savedFromResult(
  result: RoomSaveResult,
  draft: SurveyDraft,
  analysis: AnalysisResult,
  design: CorrectionDesign,
): SavedRoomProfile {
  return {
    version: 1,
    // A refine keeps the name the profile already has.
    name: result.profile.name || draft.name.trim() || 'Room',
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

/** The level check through the phone's mic stream (desktop only; needs live locating). */
export async function roomPhoneLevelCheck(request: {
  outputChannel: number | null
  levelDbfs: number
  sampleRate: number
}): Promise<MeasureLevelCheck> {
  return invoke<MeasureLevelCheck>('room_phone_level_check', { request })
}

function levelReadingFrom(check: MeasureLevelCheck): LevelReading {
  const noiseFloorDb = check.noiseFloorDbfs ?? -70
  const snrDb = check.snrDb ?? Math.max(0, check.rmsDbfs - noiseFloorDb)
  const base = {
    levelDb: check.rmsDbfs,
    noiseFloorDb,
    snrDb,
    bands: check.bands,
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

/** The take with the weakest bass SNR, which decides whether a spot is measured again (W9). */
export function weakestBandSnr(takes: MeasureTake[]): MeasureBandSnr | null {
  let weakest: MeasureBandSnr | null = null
  for (const take of takes) {
    if (take.bandSnr && (!weakest || take.bandSnr.lowDb < weakest.lowDb)) weakest = take.bandSnr
  }
  return weakest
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

/** The output channel for a speaker; `swapped` follows the person's channel swap. */
export function outputChannelFor(channel: SurveyChannel, first = 0, swapped = false): number {
  if (channel === 'both') return first
  return first + ((channel === 'right') !== swapped ? 1 : 0)
}

/** The phone records; progress follows the desktop's sweep. */
async function phoneCapture(
  request: Parameters<typeof api.remoteSurveyCapture>[0],
  onProgress?: (progress: number) => void,
): Promise<Awaited<ReturnType<typeof api.remoteSurveyCapture>>> {
  const stop = onProgress ? await followPhoneSweep(request.pointId, onProgress) : null
  try {
    return await api.remoteSurveyCapture(request)
  } finally {
    stop?.()
  }
}

/** Measure one spot: the phone records when it is the mic, else the wired input. */
export async function capturePosition(
  draft: SurveyDraft,
  point: SurveyPoint,
  channel: SurveyChannel,
  onLevel?: (levelDb: number) => void,
  onProgress?: (progress: number) => void,
  keepLiveProcessing = false,
): Promise<SurveyCaptureOutcome> {
  const label = point.note ?? `Point ${point.label}`
  const pair = draft.setup.outputPair ?? 0
  const done = await (draft.setup.micSource === 'phone'
    ? // The phone records; the desktop plays the sweep on the same outputs a wired mic would.
      phoneCapture(
        {
          draftId: draft.id,
          pointId: point.id,
          channel,
          label,
          outputRoute:
            channel === 'both'
              ? [pair, pair + 1]
              : [outputChannelFor(channel, pair, draft.setup.outputSwapped)],
          keepLiveProcessing,
        },
        onProgress,
      )
    : measurementClient.capture(
        {
          outputUid: draft.setup.outputUid,
          outputChannel: outputChannelFor(
            channel,
            draft.setup.outputPair ?? 0,
            draft.setup.outputSwapped,
          ),
          outputRoute:
            channel === 'both'
              ? [draft.setup.outputPair ?? 0, (draft.setup.outputPair ?? 0) + 1]
              : undefined,
          inputUid: draft.setup.inputUid,
          inputChannel: 0,
          loopbackChannel: loopbackChannelFor(draft),
          sampleRate: draft.setup.sampleRate || 48_000,
          durationS: 5,
          levelDbfs: testLevelDbfs(draft),
          repeats: 1,
          keepLiveProcessing,
          capture: {
            surveyId: draft.id,
            pointId: point.id,
            label,
            channel,
          },
        },
        {
          onLevel: (level) => onLevel?.(level.rmsDbfs),
          onProgress: (progress) => onProgress?.(progress.fraction),
        },
      ))
  const stored = done.capture
  if (!stored) {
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
  const storedChannel: SurveyChannel =
    stored.channel === 'left' || stored.channel === 'right' || stored.channel === 'both'
      ? stored.channel
      : channel
  const warnings = done.warnings ?? []
  const drift = stored.driftPpm === null ? null : `${stored.driftPpm.toFixed(1)} ppm`
  const channelName = storedChannel === 'left' ? 'L' : storedChannel === 'right' ? 'R' : 'Both'
  const message = [
    `Point ${point.label} ${channelName} accepted`,
    stored.snrDb === null ? null : `${stored.snrDb.toFixed(0)} dB SNR`,
    drift ? `drift ${drift}` : null,
    warnings.length > 0 ? `${warnings.length} warning${warnings.length === 1 ? '' : 's'}` : null,
  ]
    .filter(Boolean)
    .join(' · ')
  const capture: SurveyCapture = {
    handle: stored.handle,
    pointId: point.id,
    label,
    channel: storedChannel,
    sampleRate: stored.sampleRate,
    preview: stored.preview,
    peakDb: stored.peakDb,
    levelDb: stored.levelDb,
    directDelayMs: stored.directDelayMs,
    snrDb: stored.snrDb,
    rt60S: stored.rt60S,
    driftPpm: stored.driftPpm,
    driftWarning: stored.driftWarning,
    clipped: stored.clipped,
  }
  if (!isTauri && !keepLiveProcessing) saveMockCapture(draft.id, capture)
  const summary: CaptureSummary = {
    pointId: point.id,
    channel: storedChannel,
    handle: stored.handle,
    accepted: true,
    message,
    sampleRate: stored.sampleRate,
    preview: stored.preview,
    peakDb: stored.peakDb,
    levelDb: stored.levelDb,
    directDelayMs: stored.directDelayMs,
    snrDb: stored.snrDb,
    rt60S: stored.rt60S,
    driftPpm: stored.driftPpm,
    driftWarning: stored.driftWarning,
    clipped: done.clipped,
    tooQuiet: done.tooQuiet,
    bandSnr: done.bandSnr ?? weakestBandSnr(done.takes),
    warnings,
  }
  return {
    capture,
    summary,
    analysisHint: {
      directDelayMs: stored.directDelayMs,
      snrDb: stored.snrDb,
      rt60S: stored.rt60S,
    },
  }
}

/** Stop the capture in flight on whichever mic is recording it. */
export async function cancelSurveyCapture(draft: SurveyDraft): Promise<void> {
  if (draft.setup.micSource === 'phone') await api.remoteSurveyCaptureCancel()
  else await measurementClient.cancel()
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

export async function verifyPosition(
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
  // A separate position id keeps the verification sweep from overwriting the
  // seat IRs the saved profile and its design were built from.
  const verifyPoint: SurveyPoint = { ...seat, id: `${seat.id}-verify` }
  const channels: SurveyChannel[] =
    draft.setup.channelMode === 'both' ? ['both'] : ['left', 'right']
  const outcomes: SurveyCaptureOutcome[] = []
  for (const channel of channels) {
    outcomes.push(await capturePosition(draft, verifyPoint, channel, undefined, undefined, true))
  }
  const handles = outcomes
    .map((outcome) => outcome.capture?.handle)
    .filter((handle): handle is string => Boolean(handle))
  if (handles.length !== outcomes.length) {
    throw new ApiError({
      code: 'measure.no_signal',
      message: 'The verification sweep produced no impulse response.',
    })
  }
  const analysis = await roomAnalyzeCaptures({ surveyId: draft.id, handles, purpose: 'verify' })
  const target =
    design.room.target.length > 0
      ? design.room.target
      : targetResponsePoints(roomTargetValues(draft.targetValues))
  const before = design.room.deviationBefore
  const measured = analysis.magnitude
  const after = curveDeviation(measured, target)
  const predicted = design.room.deviationAfter
  const result = verificationOutcome(after, before)
  const channelCurves =
    design.room.channels && analysis.channels
      ? {
          left:
            design.room.channels.left && analysis.channels.left
              ? {
                  before: design.room.channels.left.measured,
                  after: analysis.channels.left.magnitude,
                  target: design.room.channels.left.target,
                }
              : undefined,
          right:
            design.room.channels.right && analysis.channels.right
              ? {
                  before: design.room.channels.right.measured,
                  after: analysis.channels.right.magnitude,
                  target: design.room.channels.right.target,
                }
              : undefined,
        }
      : undefined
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
        channels: channelCurves,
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

/** The mic metadata attached to a saved room profile. */
export function micFor(draft: SurveyDraft, calibrationText: string | null): RoomSaveInput['mic'] {
  const imported = draft.importedMic
  // A resumed survey has no in-memory file text; the library keeps every imported file.
  const text =
    calibrationText ??
    (imported
      ? loadMicLibrary().mics.find((mic) => mic.fileName === imported.fileName)?.calibrationText
      : undefined)
  if (draft.micId === 'imported' && draft.importedMic && text) {
    return {
      model: draft.importedMic.model,
      serial: draft.importedMic.serial ?? undefined,
      orientation: String(draft.orientation),
      calibrationText: text,
    }
  }
  return { orientation: String(draft.orientation) }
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
      // A phone mic is checked through its stream; the browser preview keeps the mock below.
      if (draft.setup.micSource === 'phone' && isTauri) {
        return levelReadingFrom(
          await roomPhoneLevelCheck({
            outputChannel: outputChannelFor('left', draft.setup.outputPair ?? 0),
            levelDbfs: testLevelDbfs(draft),
            sampleRate: draft.setup.sampleRate || 48_000,
          }),
        )
      }
      const check = await measurementClient.levelCheck(
        {
          outputUid: draft.setup.outputUid,
          outputChannel: outputChannelFor('left', draft.setup.outputPair ?? 0),
          inputUid: draft.setup.inputUid,
          sampleRate: draft.setup.sampleRate || 48_000,
          levelDbfs: testLevelDbfs(draft),
          burstS: 2,
        },
        { onLevel: (level) => onLevel?.(level.rmsDbfs) },
      )
      return levelReadingFrom(check)
    },
    capture: (draft, point, channel, onLevel, onProgress) =>
      capturePosition(draft, point, channel, onLevel, onProgress),
    cancelCapture: (draft) => cancelSurveyCapture(draft),
    restore: (draft) => restoreSurvey(draft.id),
    release: (draft) => deleteSurvey(draft.id),
    verify: (draft, design) => verifyPosition(draft, design),
    async importMic(text, fileName) {
      importedMicText = text
      const summary = await roomMicImport(text)
      return importedMicFrom(summary, fileName)
    },
    async analyze(draft, captures) {
      if (captures.length > 0) {
        const analysis = await roomAnalyzeCaptures({
          surveyId: draft.id,
          handles: captures.map((capture) => capture.handle),
        })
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
    async save({ draft, analysis, design, profileId }) {
      if (!analysis?.room || !design?.room) {
        throw new Error('Run analysis and design before saving a room profile.')
      }
      const result = await roomSaveProfile({
        name: draft.name.trim() || 'Room',
        profileId,
        analysis: analysis.room,
        design: design.room,
        mic: micFor(draft, importedMicText),
      })
      const profile = await keepSurveyCustomTarget(result.profile, draft)
      return savedFromResult({ ...result, profile }, draft, analysis, design)
    },
  }
  return createMockSurveyEngine({ ...options, providers })
}
