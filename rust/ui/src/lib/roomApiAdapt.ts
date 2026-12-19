import { call } from './api'
import type { Profile, ResponsePoint } from '@/types'
import * as api from './api'
import type { MicCalibration, MicOrientation } from './micFile'
import { roomTargetValues, targetResponseDb } from './target'
import { saveRoomTargetAs } from './roomTargets'
import { STRENGTH_PRESETS, correctionRange } from './strength'
import type {
  AnalysisResult,
  CorrectionDesign,
  SavedRoomProfile,
  SurveyDraft,
  SurveySpotCurve,
} from './survey'
import type {
  PhoneTransferResult,
  RoomAnalysis,
  RoomCaps,
  RoomDesignResult,
  RoomMicSummary,
  RoomSaveResult,
} from './roomApiTypes'
import { roomDesign } from './roomApiRoom'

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

export function adaptDesign(room: RoomDesignResult, draft: SurveyDraft): CorrectionDesign {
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

export async function designForRoom(
  room: RoomAnalysis,
  draft: SurveyDraft,
): Promise<RoomDesignResult> {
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

export function savedFromResult(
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
