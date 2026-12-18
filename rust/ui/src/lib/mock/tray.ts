import * as api from '../api'
import { navigateTo, type SettingsSectionId } from '../../onboarding/navigation'
import type { AppTabId } from '../../components/TabBar'

/** Browser preview has no tray: each command runs the in-page behaviour instead. */
export const trayCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  tray_popover_hide: () => undefined,
  tray_open_main: (args) => {
    if (args.tab) {
      navigateTo(
        args.tab as AppTabId,
        (args.section as SettingsSectionId | null) ?? undefined,
        (args.path as string | null) ?? undefined,
      )
    }
  },
  tray_apply_profile: async (args) => {
    const id = String(args.id)
    await api.profileActivate(id)
    await api.correctionApplyProfile(id)
  },
}
