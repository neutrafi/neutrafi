import type { PairOptions, RemoteSession } from '../protocol/session'
import type {
  Capability,
  CaptureRequest,
  CaptureResult,
  PositionGuidance,
  PositionUpdate,
  ProfileSummary,
  RemoteAction,
  RemoteView,
  State,
  SurveyResume,
} from '../protocol/types'
import type { CheckQuestion } from './useCheckNumber'

export const TOKEN_KEY = 'neutrafi.remote.pairingToken'
export const SESSION_KEY = 'neutrafi.remote.sessionToken'
export const DESKTOP_KEY = 'neutrafi.remote.desktopName'
export const HOST_KEY = 'neutrafi.remote.host'
export const PORT_KEY = 'neutrafi.remote.port'
export const PIN_KEY = 'neutrafi.remote.certificatePin'
export const DEMO_KEY = 'neutrafi.remote.demo'
export const MOCK_SURVEY_ID = 'srv_room01'
export const FORGOTTEN_REASON =
  'This desktop no longer lists this phone. Pair it again to reconnect.'

export type Phase = 'boot' | 'pair' | 'connecting' | 'ready'
/** `refused`: the code or token was rejected or is used up, so the typed code is stale. */
export type PairResult = 'paired' | 'refused' | 'failed'
export type Tab = 'home' | 'calibrate' | 'settings'
export type SurveyView = 'idle' | 'position' | 'capturing' | 'result' | 'ended'
export type ConnectionState = 'connecting' | 'connected' | 'offline'

export interface AppContextValue {
  phase: Phase
  tab: Tab
  /** `mock` is the demo desktop; `network` is led by the real desktop. */
  mode: RemoteSession['mode']
  setTab: (tab: Tab) => void
  connection: ConnectionState
  desktopName: string
  snapshot: State | null
  /** Effective capabilities from the last `auth_ok`. */
  capabilities: Capability[]
  showPair: boolean
  /** A pairing attempt is in progress, so the pair screen stays mounted. */
  pairing: boolean
  openPair: () => void
  closePair: () => void
  pairingError: string | null
  pair: (options: PairOptions) => Promise<PairResult>
  /** The desktop has another certificate, so this phone must pair again; the old pairing is kept. */
  pairAgain: boolean
  /** The check number to compare with the computer, or null (protocol §6.1). */
  checkQuestion: CheckQuestion | null
  answerCheck: (same: boolean) => void
  forget: () => Promise<void>
  /** Reconnect with the saved pairing; fall back to pairing if none or refused. */
  reconnect: () => Promise<void>

  surveyView: SurveyView
  guidance: PositionGuidance | null
  /** Latest `remote_view` for the survey this phone follows (v1.3). */
  remoteView: RemoteView | null
  /** Latest `position_update` dot for that survey (v1.3). */
  remotePosition: PositionUpdate | null
  /** Send a `remote_action` reply for the view on screen (v1.3). */
  sendRemoteAction: (action: RemoteAction) => void
  /** Saved survey this phone reconnected to, when the desktop has one. */
  resume: SurveyResume | null
  /** Copy for the resume banner, or null. */
  resumeText: string | null
  captureRequest: CaptureRequest | null
  captureResult: CaptureResult | null
  captureProgress: number
  joinSurvey: () => void
  beginCapture: () => void
  cancelCapture: () => void
  dismissSurvey: () => void
  nextPoint: () => void
  redoPoint: () => void
  leaveSurvey: () => void
  /** Microphone access was refused: the screen offers Open Settings. */
  micBlocked: boolean
  /** Epoch ms of the next automatic reconnect try, or null when none is pending. */
  retryAt: number | null

  setVolume: (volume: number) => void
  setMute: (mute: boolean) => void
  setNeutrafi: (enabled: boolean) => void
  bypassHold: () => void
  bypassRelease: () => void
  switchProfile: (profileId: string) => void
  switchOutput: (deviceId: string) => void
  /** Send the redacted phone log to the desktop. Rejects with the reason on failure. */
  sendPhoneLog: () => Promise<void>

  profiles: ProfileSummary[]
  activeProfile: ProfileSummary | null
  notice: string | null
  clearNotice: () => void
}
