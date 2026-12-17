import { useCallback, useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import {
  hostOpenSystemSettings,
  hostPermissions,
  hostRequestMicrophone,
  isHostSimulated,
  permissionLabel,
  type HostPermissions,
  type PermissionPane,
} from '@/lib/hostApi'
import { Row, SettingsCard, SettingsPanel, messageOf } from './SettingsParts'

export function PermissionsPanel() {
  const [perms, setPerms] = useState<HostPermissions | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const refresh = useCallback(
    () =>
      hostPermissions()
        .then((next) => {
          setPerms(next)
          setError(null)
        })
        .catch((e: unknown) => setError(messageOf(e))),
    [],
  )

  useEffect(() => {
    void refresh()
    // The user may change a switch in System Settings and come back.
    window.addEventListener('focus', refresh)
    return () => window.removeEventListener('focus', refresh)
  }, [refresh])

  const open = async (pane: PermissionPane) => {
    try {
      await hostOpenSystemSettings(pane)
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }
  const allow = async () => {
    setBusy(true)
    try {
      await hostRequestMicrophone()
      await refresh()
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      setBusy(false)
    }
  }

  const settingsButton = (pane: PermissionPane) =>
    perms?.canOpenSettings ? (
      <Button size="sm" variant="secondary" onClick={() => void open(pane)}>
        Open System Settings
      </Button>
    ) : null

  return (
    <SettingsPanel
      id="permissions"
      title="Permissions"
      intro="What Neutrafi may use on this computer. Change them in your system settings at any time."
    >
      {isHostSimulated() && (
        <p className="nf-meta" data-testid="permissions-simulated">
          Browser preview: these statuses are simulated.
        </p>
      )}
      <SettingsCard>
        <Row
          label="Microphone"
          action={
            <>
              {perms?.liveCorrection !== false && perms?.microphone === 'notDetermined' && (
                <Button size="sm" onClick={() => void allow()} disabled={busy}>
                  Allow microphone
                </Button>
              )}
              {settingsButton('microphone')}
            </>
          }
        >
          <span data-testid="permission-microphone">
            {perms ? permissionLabel(perms.microphone) : 'Checking…'}
          </span>
          {' · '}
          {perms?.liveCorrection === false
            ? 'Room measurement needs macOS 14.2 or newer in this build.'
            : 'Used only while you measure your room.'}
        </Row>
        <Row label="System audio capture" action={settingsButton('systemAudio')}>
          <span data-testid="permission-system-audio">
            {perms ? permissionLabel(perms.systemAudio) : 'Checking…'}
          </span>
          {' · '}
          {perms === null
            ? 'Checking…'
            : perms.liveCorrection === false
              ? 'Correction cannot run on this system yet.'
              : perms.platform === 'macos'
                ? 'macOS asks the first time Neutrafi starts correcting other apps, and offers no way to check beforehand.'
                : 'Needed to correct the sound other apps play.'}
        </Row>
      </SettingsCard>
      {error && (
        <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
    </SettingsPanel>
  )
}
