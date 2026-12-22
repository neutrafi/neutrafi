// Mutable state of the browser mock backend. The mock domain modules read and change it;
// `correction` is set by `index.ts` once its initial value can be built.
import type {
  CheckSettings,
  CorrectionSnapshot,
  EqLibraryEntry,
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

export interface MockState {
  settings: ReturnType<typeof defaultSettings>
  audioRunning: boolean
  correctionFaulted: boolean
  profiles: Profile[]
  activeProfileId: string | null
  correction: CorrectionSnapshot
  /** The held bypass is a comparison, which leaves the EQ on. */
  correctionKeepEq: boolean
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
  audioRunning: false,
  correctionFaulted: false,
  profiles: seedProfiles(),
  activeProfileId: DEFAULT_PROFILE_ID,
  correction: undefined as unknown as CorrectionSnapshot,
  correctionKeepEq: false,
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
  mockEqLibrary: [],
  mockEqId: 0,
  mockConfig: null,
  mockConfigProblem: null,
  mockShortcutErrors: {},
  mockLaunchAtLoginError: null,
  diagnosticsVolume: 0.4,
}
