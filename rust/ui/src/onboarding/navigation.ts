import type { AppTabId } from '@/components/TabBar'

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
}

export function navigateTo(tab: AppTabId, section?: SettingsSectionId): void {
  window.dispatchEvent(
    new CustomEvent<NavigateDetail>(NAVIGATE_EVENT, { detail: { tab, section } }),
  )
}
