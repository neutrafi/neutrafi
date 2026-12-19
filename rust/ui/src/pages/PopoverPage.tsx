import { useCallback, useEffect, useMemo, useState, type KeyboardEvent } from 'react'
import { AppMark } from '@/components/AppMark'
import { CORRECTION_FAULT_MESSAGE, correctionStatusWord } from '@/components/CorrectionControls'
import { HeadroomMeter } from '@/components/Meters'
import { ProfileChip } from '@/components/ProfileChip'
import { StatusBadge, type StatusTone } from '@/components/StatusBadge'
import { VolumeKnob } from '@/components/VolumeKnob'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { useClipped } from '@/hooks/useClip'
import { CorrectionProvider, useCorrection, useCorrectionStage } from '@/hooks/useCorrection'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { useMasterVolume } from '@/hooks/useMasterVolume'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import * as api from '@/lib/api'
import { isTauri } from '@/lib/api'
import { getAppsState, type AppsState } from '@/lib/appsApi'
import { usesGain } from '@/lib/eq'
import { formatAge, loadRoomProfile } from '@/lib/survey'
import { getVolume, subscribeVolumeChanges, volumePathLabel } from '@/lib/volumeApi'
import {
  AppWindowIcon,
  CloseIcon,
  MeasureIcon,
  OutputDeviceIcon,
  SettingsIcon,
} from '@/popover/icons'
import { applyProfile, hidePopover, onTrayEvent, openMain, TRAY_EVENTS } from '@/popover/trayApi'
import { calibrateActionPath } from '@/onboarding/navigation'
import type { GlobalEq, ProfileList, ProfileSummary } from '@/types'
import { cn } from '@/lib/utils'
import { LIVE_CORRECTION_UNAVAILABLE } from '@/lib/hostApi'

/**
 * Header status word (S-HOME-MAC-POPOVER microcopy, GLOSSARY status words).
 * Clip (the output reached 0 dBFS in the last ~2 s) outranks bypass and live.
 */
export function popoverStatus(
  outputMissing: boolean,
  running: boolean,
  starting: boolean,
  bypassed = false,
  clipped = false,
  enabled = true,
): { label: string; tone: StatusTone } {
  if (outputMissing) return { label: 'Output missing', tone: 'danger' }
  if (!running) {
    return enabled
      ? { label: 'Not running', tone: 'warning' }
      : { label: 'Correction off', tone: 'danger' }
  }
  if (starting) return { label: 'Starting…', tone: 'measuring' }
  if (running && clipped) return { label: 'Clip', tone: 'danger' }
  if (running && bypassed) return { label: 'Bypassed', tone: 'bypassed' }
  return { label: 'Live', tone: 'live' }
}

const SIGNAL_STAGES = ['Apps', 'Correction', 'EQ', 'Safety', 'Output'] as const

/** Which stages change the sound right now, apart from the output itself. */
export interface StageActivity {
  apps: boolean
  correction: boolean
  eq: boolean
  safety: boolean
}

/**
 * Lit stages of the footer signal path. Nothing lights unless audio flows to
 * an output; then Output lights and each other stage lights while it acts.
 */
export function litStages(live: boolean, active: StageActivity): ReadonlySet<string> {
  const lit = new Set<string>()
  if (!live) return lit
  lit.add('Output')
  if (active.apps) lit.add('Apps')
  if (active.correction) lit.add('Correction')
  if (active.eq) lit.add('EQ')
  if (active.safety) lit.add('Safety')
  return lit
}

/** Apps: a per-app level, mute or ducking the engine can apply is set. */
export function appsActive(state: AppsState | null): boolean {
  if (!state) return false
  const caps = state.capabilities
  const apps = state.apps.filter((app) => app.status !== 'excluded')
  const level = caps?.perAppVolume !== false && apps.some((app) => app.level < 100)
  const mute = caps?.perAppMute !== false && apps.some((app) => app.muted)
  const ducking = caps?.ducking !== false && state.duckingEnabled && state.duckLevel < 100
  return level || mute || ducking
}

/**
 * EQ: the user EQ is on with at least one band that changes the sound. The
 * desktop live chain plays the profile target only inside a room correction
 * (Correction), so the target alone does not light EQ.
 */
export function eqActive(eq: GlobalEq | null): boolean {
  if (!eq?.enabled) return false
  const graphic = eq.graphic.enabled && eq.graphic.bandsDb.some((gain) => Math.abs(gain) >= 0.05)
  const parametric =
    eq.parametric.enabled &&
    eq.parametric.bands.some(
      (band) => band.enabled && (!usesGain(band.kind) || Math.abs(band.gainDb) >= 0.05),
    )
  return graphic || parametric
}

/** Safety: the automatic headroom pulls the level down (the meter's non-zero reading). */
export function safeActive(headroomDb: number | null): boolean {
  return typeof headroomDb === 'number' && headroomDb <= -0.05
}

/** Output line under the profile capsule, e.g. "Audient iD14 · USB volume". */
export function outputLine(name: string, path: string): string {
  const label = volumePathLabel(path)
  return `${name} · ${label === 'USB' ? label : label.toLowerCase()} volume`
}

/** Apps and EQ sources for the footer, read once per popover show. */
function useStageSources(): { apps: boolean; eq: boolean } {
  const [apps, setApps] = useState<AppsState | null>(null)
  const [eq, setEq] = useState<GlobalEq | null>(null)
  useEffect(() => {
    let cancelled = false
    // A failed read leaves the stage dim rather than claim activity.
    getAppsState().then(
      (state) => {
        if (!cancelled) setApps(state)
      },
      () => {},
    )
    api.getState().then(
      (state) => {
        if (!cancelled) setEq(state.settings)
      },
      () => {},
    )
    return () => {
      cancelled = true
    }
  }, [])
  return { apps: appsActive(apps), eq: eqActive(eq) }
}

/**
 * The tray Home surface: macOS menu-bar popover and Windows flyout. The
 * desktop keeps this window alive while hidden, so every show remounts the
 * panel and re-reads volume, output, profiles and audio state.
 */
export function PopoverPage() {
  const [generation, setGeneration] = useState(0)

  useEffect(() => {
    document.title = 'Neutrafi · popover'
    let unlisten: (() => void) | undefined
    let disposed = false
    void onTrayEvent(TRAY_EVENTS.popoverShown, () => setGeneration((value) => value + 1)).then(
      (off) => {
        if (disposed) off()
        else unlisten = off
      },
    )
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [])

  useEffect(() => {
    // HOM-18: Esc hides the popover unless it first closes an open menu.
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== 'Escape') return
      if (document.querySelector('[aria-expanded="true"]')) return
      void hidePopover()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [])

  return <PopoverRoot key={generation} />
}

function PopoverRoot() {
  const correction = useCorrectionStage()
  return (
    <CorrectionProvider
      enabled={correction.snapshot?.settings.enabled ?? false}
      bypassed={correction.snapshot?.bypassed ?? false}
      onEnabledChange={correction.setEnabled}
      onBypassChange={correction.setBypass}
    >
      <PopoverPanel headroomDb={correction.snapshot?.headroomDb ?? null} />
    </CorrectionProvider>
  )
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

/** The active output's volume path (`usb`, `hardware`, `software`…), or null before the first report. */
function useVolumePath(): string | null {
  const [path, setPath] = useState<string | null>(null)
  useEffect(() => {
    let off: (() => void) | undefined
    let cancelled = false
    void subscribeVolumeChanges((change) => setPath(change.path)).then((unlisten) => {
      if (cancelled) unlisten()
      else off = unlisten
    })
    void getVolume()
      .then((current) => {
        if (!cancelled && current) setPath((previous) => previous ?? current.path)
      })
      .catch(() => {})
    return () => {
      cancelled = true
      off?.()
    }
  }, [])
  return path
}

const ICON_BUTTON =
  'inline-flex h-7 w-7 items-center justify-center rounded-full text-[var(--nf-color-text-secondary)] transition-colors hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-foreground'

/**
 * Layout follows the Liquid Glass popover design:
 * header, full-width profile capsule, output line, knob beside the
 * correction column, the room strip and the signal-path footer.
 */
function PopoverPanel({ headroomDb }: { headroomDb: number | null }) {
  const { enabled, bypassed } = useCorrection()
  const master = useMasterVolume()
  const audio = useSystemAudio()
  const profiles = useProfiles()
  const volumePath = useVolumePath()
  const room = useMemo(() => loadRoomProfile(), [])
  const clipped = useClipped()
  const sources = useStageSources()
  // Loaded without an active output (none connected, or no device backend).
  const outputMissing = master.writable && master.device === null
  const running = audio.audio.running
  const status = popoverStatus(outputMissing, running, audio.busy, bypassed, clipped, enabled)
  const lit = litStages(running && !outputMissing, {
    apps: sources.apps,
    correction: enabled && !bypassed,
    eq: sources.eq,
    safety: safeActive(headroomDb),
  })

  return (
    <div
      className={cn(
        isTauri
          ? 'h-screen w-screen overflow-hidden'
          : 'flex min-h-screen items-center justify-center bg-[var(--nf-color-surface-sunken)] p-6 max-[400px]:p-0',
      )}
    >
      <div
        data-testid="dense-popover"
        className={cn(
          'nf-glass nf-pop flex flex-col overflow-hidden px-[15px] text-foreground',
          // In the app the window is the panel: glass over the native material,
          // rounded like the material (glass.rs: 26 px on macOS, 8 px on
          // Windows, both --nf-radius-popover).
          isTauri ? 'h-full w-full rounded-popover' : 'h-[520px] w-[360px] rounded-popover',
        )}
        role="group"
        aria-label="Neutrafi menu-bar popover"
      >
        <div className="mt-[14px] flex h-6 shrink-0 items-center">
          <AppMark size={20} />
          <h1 className="nf-wordmark ml-2 text-[15px] leading-5">Neutrafi</h1>
          <StatusBadge label={status.label} tone={status.tone} className="ml-auto" />
          {/* Esc, a click outside or the tray icon hide the popover (HOM-18);
              this button serves keyboard and screen-reader users and shows when focused. */}
          <button
            type="button"
            aria-label="Close popover"
            className="nf-control sr-only focus-visible:not-sr-only focus-visible:ml-1.5 focus-visible:inline-flex focus-visible:h-6 focus-visible:w-6 focus-visible:items-center focus-visible:justify-center focus-visible:rounded-full"
            onClick={() => void hidePopover()}
          >
            <CloseIcon size={12} />
          </button>
        </div>

        <ProfileChip
          activeId={profiles.activeId}
          profiles={profiles.profiles}
          onSelect={(profile) => void profiles.select(profile)}
          className="nf-pop-profile mt-[17px] shrink-0"
        />
        {profiles.error && (
          <p
            role="alert"
            className="mt-1 text-[11px] leading-[14px] text-[var(--nf-color-feedback-danger)]"
          >
            {profiles.error}
          </p>
        )}
        <p
          className="mt-[10px] flex h-4 shrink-0 items-center gap-2 text-[12.5px] leading-4 text-[var(--nf-color-text-secondary)]"
          data-testid="popover-output"
        >
          <OutputDeviceIcon className="shrink-0" />
          <span className="min-w-0 truncate">
            {outputMissing
              ? 'No output · choose one in Outputs'
              : master.device
                ? outputLine(master.device.name, volumePath ?? master.mode)
                : 'Reading output…'}
          </span>
        </p>

        <div className="mt-4 flex min-h-0 flex-1 gap-5">
          <div className="nf-pop-knob flex w-[152px] shrink-0 flex-col items-center">
            <VolumeKnob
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
            {master.reason && (
              <p className="mt-1 text-center text-[11px] leading-[14px] text-[var(--nf-color-text-tertiary)]">
                {master.reason}
              </p>
            )}
            {master.writeError && (
              <p
                role="alert"
                className="mt-1 text-center text-[11px] leading-[14px] text-[var(--nf-color-feedback-warning)]"
              >
                {master.writeError}
              </p>
            )}
          </div>

          <div className="flex w-[156px] min-w-0 flex-col pt-[6px]">
            <PopoverCorrection />
            <div className="nf-pop-headroom mt-5">
              <HeadroomMeter compact headroomDb={headroomDb} />
            </div>
            <div className="mt-3 flex items-center gap-1.5" aria-hidden="true">
              <span className="nf-keycap">B</span>
              <span className="text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]">
                to bypass
              </span>
            </div>
          </div>
        </div>

        <div
          className="nf-pop-room mb-5 flex h-[52px] shrink-0 items-center gap-2.5 rounded-[16px] pl-[13px] pr-[11px]"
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
            onClick={() =>
              void openMain('calibrate', undefined, calibrateActionPath(room !== null))
            }
          >
            {room ? 'Verify' : 'Measure'}
          </Button>
        </div>

        <div className="-mx-[15px] flex h-[63px] shrink-0 items-center border-t border-[var(--nf-color-border-subtle)] px-[15px] pb-1">
          <ol className="flex items-center gap-[9px]" aria-label="Signal path">
            {SIGNAL_STAGES.map((stage) => {
              const on = lit.has(stage)
              return (
                <li key={stage} className="flex items-center gap-1">
                  <span
                    className={cn(
                      'h-1.5 w-1.5 rounded-full',
                      on
                        ? 'bg-[var(--nf-color-feedback-live)] shadow-[0_0_5px_var(--nf-color-feedback-live)]'
                        : 'bg-[color-mix(in_srgb,var(--nf-color-text-primary)_35%,transparent)]',
                    )}
                    aria-hidden="true"
                  />
                  <span
                    className={cn(
                      'text-[11px] leading-4',
                      on
                        ? 'font-semibold text-foreground'
                        : 'font-medium text-[var(--nf-color-text-tertiary)]',
                    )}
                  >
                    {stage}
                    <span className="sr-only">{on ? ' on' : ' off'}</span>
                  </span>
                </li>
              )
            })}
          </ol>
          <div className="-mr-1 ml-auto flex items-center gap-1">
            <button
              type="button"
              aria-label="Open Neutrafi"
              title="Open Neutrafi"
              data-testid="popover-open-main"
              className={ICON_BUTTON}
              onClick={() => void openMain()}
            >
              <AppWindowIcon />
            </button>
            <button
              type="button"
              aria-label="Settings"
              title="Settings"
              onClick={() => void openMain('settings')}
              className={ICON_BUTTON}
            >
              <SettingsIcon />
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}

/**
 * The popover's correction column: switch, status line and the hold-to-bypass
 * capsule. Same model as CorrectionControls (one switch that also starts an
 * idle audio path, pointer/Space/Enter/B hold, 600 ms latch), laid out to the
 * popover design.
 */
function PopoverCorrection() {
  const { enabled, bypassed, latched, setEnabled, beginBypass, endBypass, releaseBypass } =
    useCorrection()
  const { audio, busy, error, start, restart } = useSystemAudio()
  const perms = useHostPermissions()
  const canRun = perms?.liveCorrection !== false

  const onSwitch = (next: boolean) => {
    setEnabled(next)
    if (next && !audio.running && canRun) void start()
  }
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
  // The same words as the glossary and the spoken status.
  const shown = correctionStatusWord(enabled, bypassed, running, faulted)

  return (
    <>
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <label
            htmlFor="correction-enabled"
            className="block text-[14px] font-semibold leading-[17px]"
          >
            Correction
          </label>
          <p
            role="status"
            aria-live="polite"
            data-testid="correction-status"
            className={cn(
              'mt-1 truncate text-[12px] leading-[15px]',
              !enabled || !running || faulted
                ? 'text-[var(--nf-color-feedback-warning)]'
                : bypassed
                  ? 'text-foreground'
                  : 'text-[var(--nf-color-text-secondary)]',
            )}
          >
            <span aria-hidden="true">{shown}</span>
          </p>
        </div>
        <Switch
          id="correction-enabled"
          checked={enabled}
          onCheckedChange={onSwitch}
          aria-label="Correction"
          data-testid="correction-switch"
        />
      </div>

      {faulted && (
        <p
          role="alert"
          className="mt-1 text-[11px] leading-[14px] text-[var(--nf-color-feedback-danger)]"
        >
          {CORRECTION_FAULT_MESSAGE}{' '}
          <button
            type="button"
            disabled={busy}
            onClick={() => void restart()}
            data-testid="correction-restart"
            className="font-semibold text-foreground hover:underline disabled:opacity-60"
          >
            {busy ? 'Restarting…' : 'Restart correction'}
          </button>
        </p>
      )}

      {enabled && !audio.running && perms !== null && (
        <p className="mt-1 text-[11px] leading-[14px] text-[var(--nf-color-text-tertiary)]">
          {!canRun ? (
            LIVE_CORRECTION_UNAVAILABLE
          ) : (
            <>
              {error ? 'Audio failed · ' : 'Audio idle · '}
              {error && <span className="block">{error}</span>}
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
        onPointerDown={beginBypass}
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
          Turn Correction on to bypass.
        </p>
      )}
      <span id="bypass-hint" className="sr-only">
        Hold the button or the B key to hear the original sound. Hold longer than half a second to
        keep it bypassed, then press again to restore. Correction stays on.
      </span>
    </>
  )
}
