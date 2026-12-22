import type { SavedRoomTarget } from './roomTargets'
import type { Profile, ResponsePoint, RoomTarget } from '@/types'
import type { SurveyRoomAnalysis, SurveyRoomCaps, SurveyRoomDesign } from './survey'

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
  /** The measured output, which gets the correction; absent is the playing one. */
  output?: string
  /** Allow saving magnitude-only REW text without an IR sidecar. */
  allowMissingIr?: boolean
  /** Targets named during the survey; the room keeps them. */
  savedTargets?: SavedRoomTarget[]
  mic?: {
    model?: string
    serial?: string
    orientation?: string
    calibrationText?: string
  }
}

export interface RoomAnalyzeInput {
  surveyId: string
  /** Opaque handles from the desktop capture store. */
  handles: string[]
  /** Calibration file of the mic that recorded them; null for an uncalibrated mic. */
  micText: string | null
  /** The same for recordings of a mic that was replaced during the survey, by handle. */
  earlierMicTexts?: Record<string, string | null>
  /** Browser mock only: draw the corrected-path curve for verification. */
  purpose?: 'verify' | 'previous'
}

/** A phone mic calibration computed against a calibrated reference mic. */
export interface PhoneTransferResult {
  fileText: string
  points: Array<{ hz: number; db: number }>
  spreadDb: number
  repeatDb: number
  takes: number
}
