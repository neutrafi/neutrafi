import type { MeasureInputDevice } from '@/lib/measureApi'
import type {
  AnalysisResult,
  CaptureSummary,
  CorrectionDesign,
  ImportedMicInfo,
  LevelReading,
  SavedRoomProfile,
  SeatResponse,
  SoundMove,
  SurveyCapture,
  SurveyChannel,
  SurveyDraft,
  SurveyPoint,
  VerificationResult,
} from './types'
import type { SurveyAction } from './reducer'
import type { RefineRecord } from './storage'
import type { RoomTarget } from '@/types'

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
  defaultOutput?(): Promise<{ uid: string; outputChannels?: number; name?: string } | null>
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
  /** Move the sound to the measured channels; null when it needs no move. Rejects when it cannot. */
  playOnMeasured?(draft: SurveyDraft): Promise<SoundMove | null>
  /** Undo that move. */
  playAsBefore?(draft: SurveyDraft, move: SoundMove): Promise<boolean>
  /** The seat through the filter that the save is about to replace; null when there is none. */
  measurePrevious?(draft: SurveyDraft, refinedId?: string): Promise<SeatResponse | null>
  verify?(
    draft: SurveyDraft,
    design: CorrectionDesign | null,
    previous: SeatResponse | null,
  ): Promise<SurveyVerificationOutcome>
  importMic?(text: string, fileName: string): Promise<ImportedMicInfo>
  /** The target a saved room profile has now; null when it names none. */
  roomTarget?(profileId: string): Promise<RoomTarget | null>
}

export interface SurveyEngineOptions {
  tickMs?: number
  ticks?: number
  persist?: boolean
  initialDraft?: SurveyDraft | null
  providers?: SurveyProviders
  /** Refine the saved room profile `profileId`; `initialDraft` is its kept survey. */
  refine?: { profileId: string } & Omit<RefineRecord, 'draft'>
  /** Verify a saved room profile from its kept survey; nothing is saved. */
  verify?: { profileId: string }
}

/** The busy states the mock engine simulates on a timer. */
export type SimulatedBusy = 'analysis' | 'verify' | 'level' | 'capture' | 'design'

/**
 * What each simulated run shows while it ticks, and the action that ends it.
 * Adding a run means adding a row here and calling `run` with its key.
 */
export const SIMULATED_RUNS: Record<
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
