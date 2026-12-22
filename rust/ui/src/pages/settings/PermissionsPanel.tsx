import { useCallback, useEffect, useState } from 'react'
import { VolumeKeysAccess } from '@/components/VolumeKeysAccess'
import { Button } from '@/components/ui/button'
import {
  hostOpenSystemSettings,
  hostPermissions,
  hostRequestMicrophone,
  isHostSimulated,
  permissionLabel,
  type HostPermissions,
  type PermissionPane,
  type PermissionState,
} from '@/lib/hostApi'
import {
  getMediaKeysStatus,
  requestVolumeKeys,
  VOLUME_KEYS_PERMISSION,
  type MediaKeysStatus,
} from '@/lib/volumeApi'
import { Row, SettingsCard, SettingsPanel, messageOf } from './SettingsParts'
import {
  SOUND_UNAVAILABLE,
  NO_MIC_PROMPT_LINUX,
  NO_SYSTEM_AUDIO_PROMPT_LINUX,
  WINDOWS_MIC_PRIVACY,
} from '@/lib/hostApi'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'

/** Status text: a failed read says Unknown, not Checking forever. */
function stateText(perms: HostPermissions | null, loadFailed: boolean, state?: PermissionState) {
  if (perms && state) return permissionLabel(state)
  return loadFailed ? 'Unknown' : 'Checking…'
}

export function PermissionsPanel() {
  const [perms, setPerms] = useState<HostPermissions | null>(null)
  const [loadFailed, setLoadFailed] = useState(false)
  const [keys, setKeys] = useState<MediaKeysStatus | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const refresh = useCallback(
    () =>
      Promise.all([
        hostPermissions().then(
          (next) => {
            setPerms(next)
            setLoadFailed(false)
            setError(null)
          },
          (e: unknown) => {
            setLoadFailed(true)
            setError(messageOf(e))
          },
        ),
        getMediaKeysStatus().then(setKeys, () => setKeys(null)),
      ]),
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
  const allow = async (request: () => Promise<unknown>) => {
    setBusy(true)
    try {
      await request()
      await refresh()
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      setBusy(false)
    }
  }

  const settingsButton = (pane: PermissionPane, shown: boolean) =>
    perms?.canOpenSettings && shown ? (
      <Button size="sm" variant="secondary" onClick={() => void open(pane)}>
        {perms.platform === 'windows' ? 'Open Settings' : 'Open System Settings'}
      </Button>
    ) : null
  const micNeedsAsk = perms?.microphone === 'denied' || perms?.microphone === 'notDetermined'

  return (
    <SettingsPanel
      id="permissions"
      title="Permissions"
      intro="What Neutrafi may use on this computer. Change them in your system settings at any time."
    >
      {isHostSimulated() && (
        <p className="nf-mock-only nf-meta" data-testid="permissions-simulated">
          Browser preview: these statuses are simulated.
        </p>
      )}
      <SettingsCard>
        <Row
          label="Microphone"
          action={
            <>
              {perms?.roomMeasurement !== false &&
                perms?.microphone === 'notDetermined' &&
                perms?.platform !== 'windows' && (
                  <Button
                    size="sm"
                    onClick={() => void allow(hostRequestMicrophone)}
                    disabled={busy}
                  >
                    Allow microphone
                  </Button>
                )}
              {settingsButton('microphone', micNeedsAsk)}
            </>
          }
        >
          <span data-testid="permission-microphone">
            {stateText(perms, loadFailed, perms?.microphone)}
          </span>
          {' · '}
          {perms?.roomMeasurement === false
            ? ROOM_MEASUREMENT_UNAVAILABLE
            : perms?.platform === 'linux'
              ? NO_MIC_PROMPT_LINUX
              : perms?.platform === 'windows'
                ? WINDOWS_MIC_PRIVACY
                : 'Used only while you measure your room.'}
        </Row>
        <Row
          label="System audio capture"
          action={settingsButton('systemAudio', perms?.systemAudio !== 'unsupported')}
        >
          <span data-testid="permission-system-audio">
            {stateText(perms, loadFailed, perms?.systemAudio)}
          </span>
          {' · '}
          {perms === null
            ? stateText(perms, loadFailed)
            : perms.liveCorrection === false
              ? SOUND_UNAVAILABLE
              : perms.platform === 'windows'
                ? 'Windows loads the Neutrafi effect in its audio service. It asks for no system audio permission.'
                : perms.platform === 'macos'
                  ? 'macOS asks the first time Neutrafi starts correcting other apps, and offers no way to check beforehand.'
                  : perms.platform === 'linux'
                    ? NO_SYSTEM_AUDIO_PROMPT_LINUX
                    : 'Needed to correct the sound other apps play.'}
        </Row>
        {perms?.platform === 'macos' && (
          <Row
            label={keys ? VOLUME_KEYS_PERMISSION[keys.permission] : 'Volume keys'}
            action={
              keys && !keys.trusted ? (
                <Button
                  size="sm"
                  onClick={() => void allow(requestVolumeKeys)}
                  disabled={busy}
                  data-testid="permission-volume-keys-allow"
                >
                  Allow
                </Button>
              ) : (
                settingsButton(
                  keys?.permission === 'inputMonitoring' ? 'inputMonitoring' : 'accessibility',
                  true,
                )
              )
            }
          >
            <span data-testid="permission-volume-keys">
              {keys === null ? 'Unknown' : keys.trusted ? 'Allowed' : 'Not allowed'}
            </span>
            {' · '}
            {keys?.takeOver
              ? 'Needed so Neutrafi can take over the volume keys.'
              : 'Needed so the volume keys work on outputs without their own volume.'}
            {keys && !keys.trusted && <VolumeKeysAccess permission={keys.permission} />}
          </Row>
        )}
      </SettingsCard>
      {error && (
        <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
      {loadFailed && (
        <Button size="sm" variant="secondary" onClick={() => void refresh()}>
          Retry
        </Button>
      )}
    </SettingsPanel>
  )
}
