import { useCallback, useEffect, useMemo, useState, type KeyboardEvent } from 'react'
import { FAULT_MESSAGE } from '@/components/MainSwitchControls'
import { EffectSetupNotice } from '@/components/EffectSetupNotice'
import { blockedByOutput, switchStatus } from '@/lib/switchStatus'
import { HeadroomMeter } from '@/components/Meters'
import { ProfileChip } from '@/components/ProfileChip'
import { VolumeKnob } from '@/components/VolumeKnob'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { useCorrection } from '@/hooks/useCorrection'
import { useMainSwitch } from '@/hooks/useMainSwitch'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import type { MasterVolume } from '@/hooks/useMasterVolume'
import * as api from '@/lib/api'
import { formatAge, loadRoomProfile } from '@/lib/survey'
import { volumePathLabel } from '@/lib/volumeApi'
import { MeasureIcon, OutputDeviceIcon } from '@/popover/icons'
import { openMain, onTrayEvent, applyProfile, TRAY_EVENTS } from '@/popover/trayApi'
import { calibrateActionPath } from '@/onboarding/navigation'
import { SOUND_UNAVAILABLE } from '@/lib/hostApi'
import type { ProfileList, ProfileSummary } from '@/types'
import { cn } from '@/lib/utils'

/** Output line under the profile capsule, e.g. "Audient iD14 · USB volume". */
export function outputLine(name: string, path: string): string {
  const label = volumePathLabel(path)
  return `${name} · ${label === 'USB' ? label : label.toLowerCase()} volume`
}

function useProfiles() {
  const [profiles, setProfiles] = useState<ProfileSummary[]>([])
  const [activeId, setActiveId] = useState<string>('')
  const [error, setError] = useState<string | null>(null)

  const adopt = useCallback((list: ProfileList) => {
    setProfiles(list.profiles)
    setActiveId(list.activeId ?? list.profiles[0]?.id ?? '')
  }, [])

  // A failed read keeps the last list; the chip falls back to its built-in summaries.
  const load = useCallback(() => api.profileList().then(adopt, () => {}), [adopt])

  useEffect(() => {
    api.profileList().then(adopt, () => {})
    let unlisten: (() => void) | undefined
    let disposed = false
    void onTrayEvent(TRAY_EVENTS.profileChanged, () => void load()).then((off) => {
      if (disposed) off()
      else unlisten = off
    })
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [adopt, load])

  // A refused switch is shown, then the chip re-reads the real active profile.
  const select = useCallback(
    async (profile: ProfileSummary) => {
      setActiveId(profile.id)
      setError(null)
      try {
        await applyProfile(profile.id)
      } catch (cause) {
        setError(
          `Couldn't switch profile. ${cause instanceof Error ? cause.message : String(cause)}`,
        )
      } finally {
        void load()
      }
    },
    [load],
  )

  return { profiles, activeId, error, select }
}

/**
 * The Sound tab: profile, output, master knob, correction column, headroom and
 * the room strip. This is the popover as it was before the tabs.
 */
export function SoundTab({
  master,
  outputMissing,
  headroomDb,
}: {
  master: MasterVolume
  outputMissing: boolean
  headroomDb: number | null
}) {
  const profiles = useProfiles()
  const { enabled } = useCorrection()
  const outputId = master.output?.id
  const room = useMemo(
    () =>
      loadRoomProfile(profiles.activeId ? { id: outputId, correction: profiles.activeId } : null),
    [outputId, profiles.activeId],
  )
  return (
    <>
      <EffectSetupNotice />
      <ProfileChip
        activeId={profiles.activeId}
        profiles={profiles.profiles}
        onSelect={(profile) => void profiles.select(profile)}
        className="nf-pop-profile mt-[17px] shrink-0"
      />
      {profiles.error && (
        <p
          role="alert"
          className="mt-1 shrink-0 text-[11px] leading-[14px] text-[var(--nf-color-feedback-danger)]"
        >
          {profiles.error}
        </p>
      )}
      <div
        className="mt-1 flex h-7 shrink-0 items-center gap-2 text-[12.5px] leading-4 text-[var(--nf-color-text-secondary)]"
        data-testid="popover-output"
      >
        <OutputDeviceIcon className="shrink-0" />
        <span className="min-w-0 truncate">
          {outputMissing
            ? 'No output · choose one in Outputs'
            : master.output
              ? outputLine(master.output.name, master.path)
              : master.outputError !== null
                ? "Couldn't load outputs"
                : 'Reading output…'}
        </span>
        {master.muted && (
          <>
            <span className="ml-auto shrink-0 font-semibold text-foreground">Muted</span>
            <Button
              size="sm"
              variant="secondary"
              className="h-7 shrink-0"
              onClick={master.toggleMute}
            >
              Unmute
            </Button>
          </>
        )}
      </div>

      {/* Texts of any length may appear here, so this part scrolls: the knob is
          first and stays in view. The padding keeps its glow from being cut. */}
      <div className="-mx-[15px] flex min-h-0 flex-1 flex-col overflow-y-auto px-[15px] pt-1">
        <div className="flex shrink-0 gap-5">
          <div className="nf-pop-knob flex w-[152px] shrink-0 flex-col items-center">
            <VolumeKnob
              key={master.deviceId}
              value={master.value ?? 0}
              onChange={master.setValue}
              disabled={!master.writable || outputMissing}
              size="md"
              dialClassName="w-[146px]"
              label=""
              ariaLabel="Master volume"
              hint=""
              className="mt-[3px]"
            />
          </div>

          <div className="flex w-[156px] min-w-0 flex-col pt-[6px]">
            <PopoverSwitch />
            <div className="nf-pop-headroom mt-5">
              <HeadroomMeter compact headroomDb={headroomDb} />
            </div>
            {enabled && (
              <div className="mt-3 flex items-center gap-1.5" aria-hidden="true">
                <span className="nf-keycap">B</span>
                <span className="text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  to bypass
                </span>
              </div>
            )}
          </div>
        </div>

        {master.reason && (
          <p className="mt-2 text-[11px] leading-[14px] text-[var(--nf-color-text-tertiary)]">
            {master.reason}
          </p>
        )}
        {master.writeError && (
          <p
            role="alert"
            className="mt-2 text-[11px] leading-[14px] text-[var(--nf-color-feedback-warning)]"
          >
            {master.writeError}
          </p>
        )}

        <div className="mt-auto shrink-0 pb-5 pt-2">
          <div
            className="nf-pop-room flex h-[52px] shrink-0 items-center gap-2.5 rounded-[16px] pl-[13px] pr-[11px]"
            data-tone={room ? 'neutral' : 'warning'}
          >
            <MeasureIcon className="nf-pop-room-icon shrink-0" />
            <span className="min-w-0 flex-1">
              <span className="block truncate text-[13px] font-medium leading-4">
                {room ? 'Re-verify this room' : 'No room measured yet'}
              </span>
              {room && (
                <span className="block truncate text-[11px] leading-[14px] text-[var(--nf-color-text-secondary)]">
                  Last measured {formatAge(room.verifiedAt)}
                </span>
              )}
            </span>
            <Button
              className="h-8 w-[72px] shrink-0 rounded-full px-0"
              onClick={() => void openMain('calibrate', undefined, calibrateActionPath(room))}
            >
              {room ? 'Verify' : 'Measure'}
            </Button>
          </div>
        </div>
      </div>
    </>
  )
}

/**
 * The popover's main switch column: switch, status line and the hold-to-bypass
 * capsule. Same model as MainSwitchControls (one switch that also starts an
 * idle audio path, pointer/Space/Enter/B hold, 600 ms latch), laid out to the
 * popover design.
 */
function PopoverSwitch() {
  const {
    enabled,
    bypassed,
    latched,
    plays,
    error: switchError,
    beginBypass,
    endBypass,
    releaseBypass,
  } = useCorrection()
  const { audio, busy, error, start, restart } = useSystemAudio()
  const { canRun, perms, turn } = useMainSwitch()

  const onKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.key !== ' ' && event.key !== 'Enter') return
    event.preventDefault()
    if (!event.repeat) beginBypass()
  }
  const onKeyUp = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.key !== ' ' && event.key !== 'Enter') return
    event.preventDefault()
    endBypass()
  }

  const running = audio.running
  const faulted = audio.correctionFaulted === true
  const effectState = audio.effectState ?? ''
  const effectFault =
    effectState === 'refused' || effectState === 'fault' || effectState === 'not_loaded'
  const faultText = effectFault ? audio.message : FAULT_MESSAGE
  const shown = switchStatus({
    enabled,
    bypassed,
    running,
    plays,
    faulted,
    measuring: audio.measuring,
    steppedAside: audio.steppedAside === true,
  }).label

  return (
    <>
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <label htmlFor="main-switch" className="block text-[14px] font-semibold leading-[17px]">
            Neutrafi
          </label>
          <p
            role="status"
            aria-live="polite"
            title={shown}
            data-testid="switch-status"
            className={cn(
              'mt-1 truncate text-[12px] leading-[15px]',
              !enabled || !running || faulted
                ? 'text-[var(--nf-color-feedback-warning)]'
                : bypassed
                  ? 'text-foreground'
                  : 'text-[var(--nf-color-text-secondary)]',
            )}
          >
            {shown}
          </p>
        </div>
        <Switch
          id="main-switch"
          checked={enabled}
          // Without live correction the switch can still turn Neutrafi off.
          disabled={!canRun && !enabled}
          onCheckedChange={(next) => void turn(next)}
          aria-label="Neutrafi"
          data-testid="main-switch"
        />
      </div>

      {switchError && (
        <p
          role="alert"
          data-testid="switch-error"
          className="mt-1 text-[11px] leading-[14px] text-[var(--nf-color-feedback-danger)]"
        >
          {switchError}
        </p>
      )}

      {faulted && (
        <p
          role="alert"
          className="mt-1 text-[11px] leading-[14px] text-[var(--nf-color-feedback-danger)]"
        >
          {faultText}{' '}
          <button
            type="button"
            disabled={busy}
            onClick={() => void restart()}
            data-testid="correction-restart"
            className="font-semibold text-foreground hover:underline disabled:opacity-60"
          >
            {busy ? 'Restarting…' : 'Restart Neutrafi'}
          </button>
        </p>
      )}

      {(effectState === 'ready' || effectState === 'unsupported_format') && (
        <p
          role="status"
          className="mt-1 text-[11px] leading-[14px] text-[var(--nf-color-text-tertiary)]"
          data-testid="effect-message"
        >
          {audio.message}
        </p>
      )}

      {perms !== null &&
        (!canRun ||
          (enabled && !audio.running && !audio.measuring && !blockedByOutput(effectState))) && (
          <p className="mt-1 text-[11px] leading-[14px] text-[var(--nf-color-text-tertiary)]">
            {!canRun ? (
              SOUND_UNAVAILABLE
            ) : (
              <>
                {audio.starting ? `${audio.message} ` : error ? 'Audio failed · ' : 'Audio idle · '}
                {error && !audio.starting && <span className="block">{error}</span>}
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void start()}
                  data-testid="audio-start"
                  className="font-semibold text-foreground hover:underline disabled:opacity-60"
                >
                  {busy ? 'Starting…' : error ? 'Retry' : 'Start'}
                </button>
              </>
            )}
          </p>
        )}

      <button
        type="button"
        disabled={!enabled}
        aria-pressed={bypassed}
        aria-keyshortcuts="B"
        aria-describedby="bypass-hint"
        data-testid="bypass-button"
        onPointerDown={(event) => {
          if (event.button === 0) beginBypass()
        }}
        onPointerUp={endBypass}
        onPointerLeave={endBypass}
        onPointerCancel={endBypass}
        onKeyDown={onKeyDown}
        onKeyUp={onKeyUp}
        onClick={(event) => {
          // Assistive-tech activation (no pointer, no key events) toggles the latch.
          if (event.detail !== 0) return
          if (bypassed) releaseBypass()
          else beginBypass()
        }}
        className={cn(
          'mt-4 flex h-10 w-full shrink-0 items-center justify-center rounded-full px-3 text-center text-[13px] font-semibold leading-4 disabled:cursor-not-allowed disabled:opacity-45',
          bypassed ? 'nf-accent-fill' : 'nf-control text-foreground',
        )}
      >
        {latched ? 'Bypassed · press to restore' : bypassed ? 'Bypassed' : 'Hold to bypass'}
      </button>
      {!enabled && (
        <p className="mt-1 text-[11px] leading-[14px] text-[var(--nf-color-text-tertiary)]">
          Turn Neutrafi on to bypass.
        </p>
      )}
      <span id="bypass-hint" className="sr-only">
        Hold the button or the B key to hear the original sound. Hold longer than half a second to
        keep it bypassed, then press again to restore. Neutrafi stays on.
      </span>
    </>
  )
}
