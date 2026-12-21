// Mutable state of the browser mock backend. The mock domain modules read and change it;

import type {
  CheckSettings,
  CorrectionSettings,
  EqLibraryEntry,
  GlobalEq,
  Profile,
  RemoteDevice,
  RemotePairing,
  RemoteSurveySnapshot,
} from '../../types'
import type { ConfigProblem, UserConfig } from '../configTypes'
import { IDLE_CHECK } from '../check'
import { defaultSettings } from '../eq'
import { DEFAULT_PROFILE_ID, seedProfiles } from '../profiles'
import { seedRemoteDevices } from './mockFixtures'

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
