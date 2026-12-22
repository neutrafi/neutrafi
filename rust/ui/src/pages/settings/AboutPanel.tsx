import { useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import { hostAppInfo, hostOpenUrl, isHostSimulated, type HostInfo } from '@/lib/hostApi'
import { Row, SettingsCard, SettingsPanel, messageOf } from './SettingsParts'

/** Components shipped with, or built into, Neutrafi, with their licences. */
const THIRD_PARTY: ReadonlyArray<{ name: string; licence: string; used: string }> = [
  { name: 'nice-plug', licence: 'ISC', used: 'Plugin framework (bundled)' },
  { name: 'clap-wrapper', licence: 'MIT', used: 'Wraps the plugin as VST3 and AU' },
  { name: 'VST3 SDK (3.8 or newer)', licence: 'MIT', used: 'VST3 plugin format' },
  { name: 'AudioUnitSDK', licence: 'Apache-2.0', used: 'AU plugin format' },
  { name: 'Inter', licence: 'OFL-1.1', used: 'Plugin editor text' },
  { name: 'JetBrains Mono', licence: 'OFL-1.1', used: 'Plugin editor wordmark and numbers' },
]

export function AboutPanel() {
  const [info, setInfo] = useState<HostInfo | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    hostAppInfo()
      .then(setInfo)
      .catch((e: unknown) => setError(messageOf(e)))
  }, [])

  const openSource = async () => {
    if (!info) return
    try {
      await hostOpenUrl(info.sourceUrl)
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }

  return (
    <SettingsPanel id="about" title="About" intro="Neutrafi is free software.">
      <SettingsCard>
        <Row label="Version">
          <span data-testid="about-version">{info ? info.version : 'Loading…'}</span>
          {isHostSimulated() && ' (browser preview)'}
        </Row>
        <Row label="Licence">
          <span data-testid="about-licence">{info?.license ?? 'AGPL-3.0-only'}</span>
          {' · '}You may use, study, share and change it under the GNU Affero General Public
          Licence.
        </Row>
        <Row
          label="Source code"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => void openSource()}
              disabled={!info}
            >
              Open source page
            </Button>
          }
        >
          {info?.sourceUrl ?? ''}
        </Row>
        {error && (
          <p role="alert" className="mt-2 text-[12px] text-[var(--nf-color-feedback-danger)]">
            {error}
          </p>
        )}
      </SettingsCard>

      <SettingsCard title="Third-party components">
        <p className="mb-2 text-[11px] text-[var(--nf-color-text-secondary)]">
          The plugin builds use the components below. A generated list of every library in the
          desktop app is not bundled yet.
        </p>
        <ul className="flex flex-col" data-testid="about-third-party">
          {THIRD_PARTY.map((item) => (
            <li
              key={item.name}
              className="flex flex-wrap items-baseline justify-between gap-2 border-t border-[var(--nf-color-border-subtle)] py-1.5 first:border-t-0"
            >
              <span className="text-[12px] font-medium">{item.name}</span>
              <span className="text-[11px] text-[var(--nf-color-text-secondary)]">
                {item.licence} · {item.used}
              </span>
            </li>
          ))}
        </ul>
      </SettingsCard>
    </SettingsPanel>
  )
}
