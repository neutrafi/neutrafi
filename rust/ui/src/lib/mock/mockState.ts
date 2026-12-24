// Mutable state of the browser mock backend. The mock domain modules read and change it;

import type {
  CheckSettings,
  CorrectionSettings,
  EqLibraryEntry,
  GlobalEq,
  OutputSound,
  Profile,
  RemoteDevice,
  RemotePairing,
  RemotePairingQuestion,
  RemoteSurveySnapshot,
  TargetRef,
} from '../../types'
import type { ConfigProblem, UserConfig } from '../configTypes'
import { IDLE_CHECK } from '../check'
import { defaultSettings } from '../eq'
import { DEFAULT_PROFILE_ID, seedProfiles } from '../profiles'
import { seedRemoteDevices } from './mockFixtures'

/** The output that plays when the preview starts (`outputs.ts`). */
export const MOCK_OUTPUT_ID = 'out-main'

/** What the desktop's `CorrectionControl` holds; the snapshot is derived from it. */
interface MockCorrection {
  /** The main switch, which no profile changes. */
  on: boolean
  /** The active profile's correction; its own `enabled` is not used. */
  design: CorrectionSettings
  preview: CorrectionSettings | null
  bypassed: boolean
  /** The held bypass is a comparison, which leaves the EQ on. */
  keepEq: boolean
  compareOffsetDb: number
}

export interface MockState {
  /** The output that plays. Its sound is the fields up to `activeProfileId`. */
  playing: string
  playingName: string
  target: TargetRef
  /** The sound of every other output that has one. */
  otherSounds: Record<string, OutputSound>
  settings: ReturnType<typeof defaultSettings>
  eqEntryId: string | null
  /** The EQ the A/B plays in place of `settings`. */
  eqAudition: GlobalEq | null
  audioRunning: boolean
  effectState: string | null
  correctionFaulted: boolean
  profiles: Profile[]
  activeProfileId: string | null
  correction: MockCorrection
  checkSettings: CheckSettings
  remoteOn: boolean
  remoteError: string | null
  remotePairing: RemotePairing | null
  remoteQuestion: RemotePairingQuestion | null
  remoteDevices: RemoteDevice[]
  remoteSurvey: RemoteSurveySnapshot | null
  mockSavedDraftId: string | null
  mockLinkExpired: boolean
  mockPhoneCaptureRun: number
  mockProfileFiles: Map<string, string>
  mockProfileVersions: Map<string, { previous?: Profile; refined?: Profile }>
  /** The survey or analysis each saved room came from. */
  mockRoomSources: Map<string, string>
  mockEqLibrary: EqLibraryEntry[]
  mockEqId: number
  mockConfig: UserConfig | null
  mockConfigProblem: ConfigProblem | null
  mockShortcutErrors: Record<string, string>
  mockLaunchAtLoginError: string | null
  diagnosticsVolume: number
}

export const mockState: MockState = {
  playing: MOCK_OUTPUT_ID,
  playingName: '',
  target: { preset: 'flat' },
  otherSounds: {},
  settings: defaultSettings(),
  eqEntryId: null,
  eqAudition: null,
  audioRunning: false,
  effectState: null,
  correctionFaulted: false,
  profiles: seedProfiles(),
  activeProfileId: DEFAULT_PROFILE_ID,
  // Set by `index.ts` once the active profile's correction can be read.
  correction: undefined as unknown as MockCorrection,
  checkSettings: IDLE_CHECK,
  remoteOn: false,
  remoteError: null,
  remotePairing: null,
  remoteQuestion: null,
  remoteDevices: seedRemoteDevices(),
  remoteSurvey: null,
  mockSavedDraftId: null,
  mockLinkExpired: false,
  mockPhoneCaptureRun: 0,
  mockProfileFiles: new Map<string, string>(),
  mockProfileVersions: new Map(),
  mockRoomSources: new Map(),
  mockEqLibrary: [],
  mockEqId: 0,
  mockConfig: null,
  mockConfigProblem: null,
  mockShortcutErrors: {},
  mockLaunchAtLoginError: null,
  diagnosticsVolume: 0.4,
}
