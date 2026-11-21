import { Button } from '@/components/ui/button'
import { navigateTo } from '@/onboarding/navigation'
import { openWizard } from '@/onboarding/onboardingStore'
import { Row, SettingsCard, SettingsPanel } from './SettingsParts'

/**
 * General. "Launch at login" is deliberately absent: the desktop app has no
 * autostart support yet, and a switch that does nothing would be untrue.
 */
export function GeneralPanel() {
  return (
    <SettingsPanel id="general" title="General">
      <SettingsCard>
        <Row
          label="Setup guide"
          action={
            <Button size="sm" variant="secondary" onClick={openWizard} data-testid="rerun-setup">
              Run setup again
            </Button>
          }
        >
          Choose your output, review permissions and decide how to correct your sound.
        </Row>
        <Row
          label="Theme, density, accent and contrast"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => navigateTo('settings', 'appearance')}
            >
              Open Appearance
            </Button>
          }
        >
          These live under Appearance.
        </Row>
      </SettingsCard>
    </SettingsPanel>
  )
}
