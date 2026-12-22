import { useEffect } from 'react'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { audioExplained } from '@/lib/api'
import { OnboardingWizard } from './OnboardingWizard'
import { openWizard, shouldAutoOpenWizard, useOnboarding } from './onboardingStore'

/**
 * Mounts the wizard; opens it once on a fresh install (see onboardingStore).
 * Lets audio start by itself once setup is over. macOS then asks about system
 * audio, so there only after the Permissions step explained it.
 */
export function OnboardingHost() {
  const { state, wizardOpen } = useOnboarding()
  const platform = useHostPermissions()?.platform
  const audioMayStart =
    platform !== undefined &&
    state.wizardDone &&
    !wizardOpen &&
    (state.permissionsSeen || platform !== 'macos')
  useEffect(() => {
    if (audioMayStart) audioExplained().catch(() => {})
  }, [audioMayStart])
  useEffect(() => {
    if (shouldAutoOpenWizard()) openWizard()
  }, [])
  return wizardOpen ? <OnboardingWizard /> : null
}
