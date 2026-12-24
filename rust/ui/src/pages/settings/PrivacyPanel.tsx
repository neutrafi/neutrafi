import { useEffect, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { clearStorage, storageUsage } from '@/lib/capturePersistence'
import { OnlineSearchRow } from './OnlineSearchRow'
import { Row, SettingsCard, SettingsPanel, messageOf } from './SettingsParts'

export function PrivacyPanel() {
  const [bytes, setBytes] = useState<number | null>(null)
  const [usageFailed, setUsageFailed] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [confirming, setConfirming] = useState(false)
  const [cleared, setCleared] = useState(false)

  const loadUsage = () =>
    storageUsage().then(
      (next) => {
        setBytes(next)
        setUsageFailed(false)
        setError(null)
      },
      (e: unknown) => {
        setUsageFailed(true)
        setError(messageOf(e))
      },
    )

  useEffect(() => {
    void loadUsage()
  }, [])

  const clear = async () => {
    try {
      await clearStorage()
      setBytes(0)
      setCleared(true)
      setError(null)
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      setConfirming(false)
    }
  }

  return (
    <SettingsPanel
      id="privacy"
      title="Privacy"
      intro="Neutrafi works on this computer. There is no account, no analytics and no audio is uploaded."
    >
      <SettingsCard title="What is stored, and where">
        <Row label="Profiles and corrections">
          Saved in Neutrafi&apos;s data folder on this computer.
        </Row>
        <Row label="Measurement recordings">
          Each measured spot is saved as an impulse response, the room's measured reply to the test
          sweep. The raw microphone recording is not kept. Files stay in Neutrafi's data folder
          until you delete the survey, and a survey untouched for 30 days is deleted when Neutrafi
          starts. Nothing is recorded outside a measurement.
        </Row>
        <Row label="Appearance and setup choices">
          Saved in Neutrafi&apos;s settings on this computer.
        </Row>
        <Row label="Remote">
          Only when Remote is on, and only on your local network and your Tailscale network if you
          use one. The computer&apos;s name is visible on the local network while Remote is on, and
          the port opens at each start while Remote is on.
        </Row>
      </SettingsCard>

      <SettingsCard title="Online search">
        <OnlineSearchRow />
      </SettingsCard>

      <SettingsCard title="Measurement data">
        <Row
          label="Saved measurement recordings"
          action={
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setConfirming(true)}
              disabled={bytes === null || bytes === 0}
              title={bytes === 0 ? 'No recordings are saved.' : undefined}
            >
              Clear measurement data
            </Button>
          }
        >
          <span data-testid="privacy-usage">
            {bytes === null
              ? usageFailed
                ? 'Unavailable'
                : 'Checking…'
              : `${(bytes / 1_000_000).toFixed(1)} MB`}
          </span>
          {usageFailed && (
            <Button variant="secondary" size="sm" onClick={() => void loadUsage()}>
              Retry
            </Button>
          )}
        </Row>
        {cleared && (
          <p role="status" className="mt-2 text-[12px]" data-testid="privacy-cleared">
            Measurement data cleared. Your profiles were not touched.
          </p>
        )}
        {error && (
          <p role="alert" className="mt-2 text-[12px] text-[var(--nf-color-feedback-danger)]">
            {error}
          </p>
        )}
      </SettingsCard>

      {confirming && (
        <AccessibleDialog
          title="Clear measurement data?"
          description="This permanently deletes the recordings saved from room measurements. Your profiles and saved corrections are kept."
          onClose={() => setConfirming(false)}
          testId="privacy-confirm"
          widthClass="max-w-[440px]"
          footer={
            <>
              <Button variant="secondary" onClick={() => setConfirming(false)} data-autofocus>
                Cancel
              </Button>
              <Button variant="destructive" onClick={() => void clear()}>
                Delete recordings
              </Button>
            </>
          }
        >
          <p className="text-[12px] text-[var(--nf-color-text-secondary)]">
            You cannot undo this. A measurement that is still in progress would need to be measured
            again.
          </p>
        </AccessibleDialog>
      )}
    </SettingsPanel>
  )
}
