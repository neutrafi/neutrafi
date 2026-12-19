import { call, ApiError, isTauri } from './api'
import type { CustomCurve, Profile, ResponsePoint, RoomTarget } from '@/types'
import * as api from './api'
import { deleteSurvey, restoreSurvey, saveMockCapture } from './capturePersistence'
import { followPhoneSweep } from './phoneSweep'
import {
  measurementClient,
  type MeasureBandSnr,
  type MeasureLevelCheck,
  type MeasureTake,
} from './measureApi'
import { type MicCalibration, type MicOrientation } from './micFile'
import { loadMicLibrary } from './micLibrary'
import { testLevelDbfs } from './levelPrompts'
import { roomTargetValues, targetResponseDb, targetResponsePoints } from './target'
import { saveRoomTargetAs } from './roomTargets'
import { STRENGTH_PRESETS, correctionRange } from './strength'
import {
  createDemoDraft,
  createMockSurveyEngine,
  curveDeviation,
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
  type SurveySpotCurve,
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
type RoomCaps = SurveyRoomCaps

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

function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer)
  let binary = ''
  const chunk = 0x8000
  for (let index = 0; index < bytes.length; index += chunk) {
    binary += String.fromCharCode(...bytes.subarray(index, index + chunk))
  }
  return btoa(binary)
}

let lastImportedAnalysis: RoomAnalysis | null = null

/** Import a WAV/REW file. Bytes go to the backend; the browser mock reads the same bytes. */
export async function roomImportIrFile(file: File): Promise<RoomAnalysis> {
  const kind = /\.wav$/i.test(file.name) ? 'wav' : 'rew'
  const bytes = arrayBufferToBase64(await file.arrayBuffer())
  const analysis = await call<RoomAnalysis>('room_import_ir', {
    path: null,
    bytes,
    kind,
    name: file.name,
  })
  lastImportedAnalysis = analysis
  return analysis
}

/** Simulate one of the synthetic shoebox presets. */
async function roomSimulate(preset: string): Promise<RoomAnalysis> {
  return call<RoomAnalysis>('room_simulate', { preset })
}

export interface RoomAnalyzeInput {
  surveyId: string
  /** Opaque handles from the desktop capture store. */
  handles: string[]
  /** Browser mock only: draw the corrected-path curve for verification. */
  purpose?: 'verify'
}

export async function roomAnalyzeCaptures(input: RoomAnalyzeInput): Promise<RoomAnalysis> {
  if (input.handles.length === 0) {
    throw new ApiError({
      code: 'room.analyze.empty',
      message: 'No measurement captures were provided.',
    })
  }
  const analysis = await call<RoomAnalysis>('room_analyze_captures', {
    surveyId: input.surveyId,
    handles: input.handles,
    purpose: input.purpose,
  })
  lastImportedAnalysis = analysis
  return analysis
}

/** Design an IIR correction from a cached analysis or explicit magnitude points. */
export async function roomDesign(request: RoomDesignRequest): Promise<RoomDesignResult> {
  return call<RoomDesignResult>('room_design', {
    request: {
      analysisId: request.analysisId ?? null,
      magnitude: request.magnitude ?? null,
      target: request.target,
      caps: request.caps ?? null,
      correctLevel: request.correctLevel ?? false,
      alignArrival: request.alignArrival ?? null,
      roomTarget: request.roomTarget ?? null,
      fitMagnitude: request.fitMagnitude ?? null,
      channelSelection: request.channelSelection ?? null,
    },
  })
}

function dispatchProfilesChanged(): void {
  if (typeof window === 'undefined') return
  window.dispatchEvent(new Event('neutrafi:profiles-changed'))
}

/** Persist the room profile + IR sidecar and create/activate the nf-profile. */
export async function roomSaveProfile(input: RoomSaveInput): Promise<RoomSaveResult> {
  const result = await call<RoomSaveResult>('room_save_profile', {
    request: {
      name: input.name,
      analysis: input.analysis,
      design: input.design,
      mic: input.mic ?? null,
      profileId: input.profileId ?? null,
      activate: input.activate ?? null,
      allowMissingIr: input.allowMissingIr ?? null,
    },
  })
  dispatchProfilesChanged()
  return result
}

/** Write the saved profile's filters as CamillaDSP YAML. */
export async function roomExportCamillaFile(profileId: string, path: string): Promise<void> {
  return call<void>('room_export_camilla', { profileId, path })
}

/** Write the saved profile's filters as a 32-bit float WAV at `sampleRate`. */
export async function roomExportWavFile(
  profileId: string,
  sampleRate: number,
  path: string,
): Promise<void> {
  return call<void>('room_export_wav', { profileId, sampleRate, path })
}

/** Every room target card, add-on and overlay, in display order. */
export async function roomTargetCatalog(): Promise<RoomCurveInfo[]> {
  return call<RoomCurveInfo[]>('room_target_catalog')
}

/** The room target response in dB on 96 log-spaced points from 20 Hz to 20 kHz. */
export async function roomTargetCurve(target: RoomTargetSpec): Promise<RoomPoint[]> {
  return call<RoomPoint[]>('room_target_curve', { roomTarget: target })
}

/** Parse a REW house curve or CSV file into a custom curve, 0 dB at 1 kHz. */
export async function roomTargetParseCurve(text: string): Promise<CustomCurve> {
  return call<CustomCurve>('room_target_parse_curve', { text })
}

/** A custom curve as REW house-curve text. */
export async function roomTargetExportCurve(curve: CustomCurve): Promise<string> {
  return call<string>('room_target_export_curve', { curve })
}

/**
 * Re-design a saved room profile toward another room target from its stored
 * measurements. Nothing is written; the UI shows the result to compare.
 */
export async function roomRedesign(
  profileId: string,
  roomTarget: RoomTargetSpec,
): Promise<RoomDesignResult> {
  return call<RoomDesignResult>('room_redesign', { profileId, roomTarget })
}

/**
 * Re-design toward `roomTarget`, save the new filters into the room and
 * speaker profiles, and apply them when this profile is active.
 */
export async function roomApplyTarget(
  profileId: string,
  roomTarget: RoomTargetSpec,
): Promise<Profile> {
  return call<Profile>('room_apply_target', { profileId, roomTarget })
}

/** Parse a microphone calibration file through nf-room. */
export async function roomMicImport(text: string): Promise<RoomMicSummary> {
  return call<RoomMicSummary>('room_mic_import', { text })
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
  return call<PhoneTransferResult>('room_phone_transfer', { request })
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
async function roomPhoneLevelCheck(request: {
  outputChannel: number | null
  levelDbfs: number
  sampleRate: number
}): Promise<MeasureLevelCheck> {
  return call<MeasureLevelCheck>('room_phone_level_check', { request })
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
