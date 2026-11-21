import { useEffect } from 'react'
import { OnboardingWizard } from './OnboardingWizard'
import { openWizard, shouldAutoOpenWizard, useOnboarding } from './onboardingStore'

/** Mounts the wizard; opens it once on a fresh install (see onboardingStore). */
export function OnboardingHost() {
  const { wizardOpen } = useOnboarding()
  useEffect(() => {
    if (shouldAutoOpenWizard()) openWizard()
  }, [])
  return wizardOpen ? <OnboardingWizard /> : null
}
