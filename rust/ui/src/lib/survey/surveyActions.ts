import type { MeasureInputDevice } from '@/lib/measureApi'
import type { SavedRoomTarget } from '@/lib/roomTargets'
import type { TargetPresetId, TargetValues } from '@/lib/target'
import type { RoomTarget } from '@/types'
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
  SoundMove,
  SpeakerCheck,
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

export type SurveyAction =
  | { type: 'start'; demo?: boolean }
  | { type: 'verifyStart'; draft: SurveyDraft; profileId: string }
  | { type: 'resume'; draft?: SurveyDraft | null }
  | {
      type: 'refine'
      draft: SurveyDraft
      profileId: string
      seatAnchor?: SurveyState['seatAnchor']
      roomTarget?: RoomTarget
    }
  | { type: 'refineTarget'; target: RoomTarget }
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
      outputName?: string
      permission?: PermissionState | null
    }
  | { type: 'devicesFailed'; message: string }
  | { type: 'permissionBusy' }
  | { type: 'permissionLoaded'; status: PermissionState }
  | { type: 'micImported'; mic: ImportedMicInfo }
  | { type: 'uncapturePoint'; id: string; channel?: SurveyChannel }
  | { type: 'setSpeakerCheck'; check: SpeakerCheck }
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
      /** Raw backend text, kept for a Details disclosure. */
      detail?: string | null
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
  | { type: 'soundMoved'; move: SoundMove | null }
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
  | { type: 'inputSwapResolved' }
  | { type: 'outputSwapResolved' }
