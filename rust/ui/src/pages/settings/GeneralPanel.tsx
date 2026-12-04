import { Button } from '@/components/ui/button'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { navigateTo } from '@/onboarding/navigation'
import { openWizard } from '@/onboarding/onboardingStore'
import { Row, SettingsCard, SettingsPanel } from './SettingsParts'
import { VolumeKeysRow } from './VolumeKeysRow'

/**
 * General. "Launch at login" is deliberately absent: the desktop app has no
 * autostart support yet, and a switch that does nothing would be untrue.
 */
export function GeneralPanel() {
  const systemAudio = useSystemAudio()
  return (
    <SettingsPanel id="general" title="General">
      <SettingsCard>
        <Row
          label="System audio"
          action={
            <Button
              size="sm"
              variant="secondary"
              disabled={!systemAudio.audio.running || systemAudio.busy}
              onClick={() => void systemAudio.stop()}
              data-testid="stop-system-audio"
            >
              Stop system audio
            </Button>
          }
        >
          {systemAudio.audio.running
            ? 'Neutrafi is applying Correction to your Mac’s sound. Stop it to hear the original sound.'
            : 'System audio is idle. Start it from Correction on Home.'}
        </Row>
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
        <VolumeKeysRow />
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
