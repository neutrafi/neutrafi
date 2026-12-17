import * as api from '@/lib/api'
import { invokeReal, isTauri } from '@/lib/api'
import { navigateTo, type SettingsSectionId } from '@/onboarding/navigation'
import type { AppTabId } from '@/components/TabBar'

/**
 * Bridge between the tray popover window and the desktop shell. In a browser
 * preview there is no tray, so each call falls back to the in-page behaviour.
 */

/** Events the desktop emits (see `rust/apps/desktop/src/tray/mod.rs`). */
export const TRAY_EVENTS = {
  profileChanged: 'profile://changed',
  audioChanged: 'audio://changed',
  navigate: 'app://navigate',
  popoverShown: 'tray://popover-shown',
  correctionChanged: 'correction://changed',
  deviceChanged: 'device://changed',
  /** Payload `true` while the output clip latch holds, `false` when it falls back. */
  clip: 'audio://clip',
} as const

/** Hide the popover (Esc, close button). */
export async function hidePopover(): Promise<void> {
  if (isTauri) await invokeReal<void>('tray_popover_hide')
}

/** Show the main window, optionally on a tab and route (Open Neutrafi, Settings, Verify). */
export async function openMain(
  tab?: AppTabId,
  section?: SettingsSectionId,
  path?: string,
): Promise<void> {
  if (isTauri) {
    await invokeReal<void>('tray_open_main', {
      tab: tab ?? null,
      section: section ?? null,
      path: path ?? null,
    })
    return
  }
  if (tab) navigateTo(tab, section, path)
}

/**
 * Switch profile from the popover. The shell activates it and loads its
 * correction, then tells the main window, so both stay on the same profile.
 */
export async function applyProfile(id: string): Promise<void> {
  if (isTauri) {
    await invokeReal<void>('tray_apply_profile', { id })
    return
  }
  await api.profileActivate(id)
  await api.correctionApplyProfile(id)
}

/** Listen to a desktop event; resolves to an unsubscribe function. */
export async function onTrayEvent<T = unknown>(
  event: string,
  handler: (payload: T) => void,
): Promise<() => void> {
  if (!isTauri) return () => {}
  try {
    const { listen } = await import('@tauri-apps/api/event')
    return await listen<T>(event, (message) => handler(message.payload))
  } catch {
    return () => {}
  }
}
