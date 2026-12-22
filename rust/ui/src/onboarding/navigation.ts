import type { AppTabId } from '@/components/TabBar'
import type { SavedRoomProfile } from '@/lib/survey'

/**
 * Cross-page navigation without prop drilling. App.tsx listens for these and
 * switches tab (and Settings section), so the wizard, the Home checklist and
 * Settings can all deep-link without touching each other's props.
 */

export type SettingsSectionId =
  | 'appearance'
  | 'general'
  | 'shortcuts'
  | 'hud'
  | 'remote'
  | 'plugin'
  | 'permissions'
  | 'privacy'
  | 'diagnostics'
  | 'about'

export const NAVIGATE_EVENT = 'neutrafi:navigate'

export interface NavigateDetail {
  tab: AppTabId
  section?: SettingsSectionId
  path?: string
}

const VERIFY_PATH = '/calibrate/verify'
const MEASURE_PATH = '/calibrate/survey?mode=new'

/** The check of one saved room, which stays that room when another output plays. */
export function verifyPath(profileId?: string): string {
  return profileId ? `${VERIFY_PATH}?profile=${encodeURIComponent(profileId)}` : VERIFY_PATH
}

/** Where Verify goes: verification for a saved room profile, otherwise a measurement. */
export function calibrateActionPath(room: SavedRoomProfile | null): string {
  return room ? verifyPath(room.profileId) : MEASURE_PATH
}

export function navigateTo(tab: AppTabId, section?: SettingsSectionId, path?: string): void {
  if (path && typeof window !== 'undefined') {
    window.history.pushState(null, '', path)
    window.dispatchEvent(new Event('popstate'))
  }
  window.dispatchEvent(
    new CustomEvent<NavigateDetail>(NAVIGATE_EVENT, { detail: { tab, section, path } }),
  )
}
