import { useEffect, useState } from 'react'
import { AppMark } from '@/components/AppMark'
import { StatusBadge, type StatusTone } from '@/components/StatusBadge'
import { useClipped } from '@/hooks/useClip'
import { CorrectionProvider, useCorrection, useCorrectionStage } from '@/hooks/useCorrection'
import { useMasterVolume } from '@/hooks/useMasterVolume'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import * as api from '@/lib/api'
import { isTauri } from '@/lib/api'
import { getAppsState, subscribeAppsChanges, type AppsState } from '@/lib/appsApi'
import { usesGain } from '@/lib/eq'
import { correctionOffWord } from '@/lib/correctionStatus'
import { cn } from '@/lib/utils'
import { AppWindowIcon, CloseIcon, SettingsIcon } from '@/popover/icons'
import { hidePopover, onTrayEvent, openMain, TRAY_EVENTS } from '@/popover/trayApi'
import type { CorrectionSnapshot, GlobalEq } from '@/types'
import { AppsTab } from './popover/AppsTab'
import { DeviceTab } from './popover/DeviceTab'
import { PopoverTabs, type PopoverTab } from './popover/PopoverTabs'
import { SoundTab } from './popover/SoundTab'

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
  steppedAside = false,
): { label: string; tone: StatusTone } {
  if (outputMissing) return { label: 'Output missing', tone: 'danger' }
  if (!running) {
    return enabled
      ? { label: 'Not running', tone: 'warning' }
      : { label: correctionOffWord(steppedAside), tone: 'danger' }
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

/**
 * The app list for the Apps tab and the footer's Apps stage. Read on mount and
 * again on every apps change, so a level set in the tray lights the stage.
 */
function useAppsState() {
  const [state, setState] = useState<AppsState | null>(null)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    const refresh = () => {
      // A failed read keeps the last list; the Apps tab shows the error.
      getAppsState().then(
        (next) => {
          if (cancelled) return
          setState(next)
          setError(null)
        },
        (caught: unknown) => {
          if (!cancelled) setError(caught instanceof Error ? caught.message : String(caught))
        },
      )
    }
    refresh()
    void subscribeAppsChanges(refresh).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])
  return { state, error, update: setState }
}

/**
 * The user EQ for the footer's EQ stage; a failed read leaves the stage dim.
 * Read again with every correction snapshot, which an EQ change also sends.
 */
function useEqSettings(correction: CorrectionSnapshot | null): GlobalEq | null {
  const [eq, setEq] = useState<GlobalEq | null>(null)
  useEffect(() => {
    let cancelled = false
    api.getState().then(
      (state) => {
        if (!cancelled) setEq(state.settings)
      },
      () => {},
    )
    return () => {
      cancelled = true
    }
  }, [correction])
  return eq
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
      eqHeard={correction.snapshot?.eqHeard}
      onEnabledChange={correction.setEnabled}
      onBypassChange={correction.setBypass}
    >
      <PopoverPanel correction={correction.snapshot} />
    </CorrectionProvider>
  )
}

const ICON_BUTTON =
  'inline-flex h-7 w-7 items-center justify-center rounded-full text-[var(--nf-color-text-secondary)] transition-colors hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-foreground'

/**
 * Layout follows the Liquid Glass popover design: header, tabs, the active
 * tab, and the signal-path footer. The footer and header stay on every tab.
 */
function PopoverPanel({ correction }: { correction: CorrectionSnapshot | null }) {
  const { enabled, bypassed, eqHeard } = useCorrection()
  const master = useMasterVolume()
  const audio = useSystemAudio()
  const apps = useAppsState()
  const eq = useEqSettings(correction)
  const clipped = useClipped()
  const [tab, setTab] = useState<PopoverTab>('sound')
  // Loaded without an active output (none connected, or no device backend).
  const outputMissing = master.loaded && master.device === null
  const running = audio.audio.running
  const status = popoverStatus(
    outputMissing,
    running,
    audio.busy,
    bypassed,
    clipped,
    enabled,
    audio.audio.steppedAside === true,
  )
  const lit = litStages(running && !outputMissing, {
    apps: appsActive(apps.state),
    correction: enabled && !bypassed && (correction?.stageCount ?? 0) > 0,
    eq: eqHeard && eqActive(eq),
    safety: safeActive(correction?.headroomDb ?? null),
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

        <PopoverTabs active={tab} onChange={setTab} className="mt-3 shrink-0" />
        <div
          role="tabpanel"
          id="popover-tabpanel"
          aria-labelledby={`popover-tab-${tab}`}
          className="flex min-h-0 flex-1 flex-col"
        >
          {tab === 'sound' && (
            <SoundTab
              master={master}
              outputMissing={outputMissing}
              headroomDb={correction?.headroomDb ?? null}
            />
          )}
          {tab === 'apps' && (
            <AppsTab
              master={master}
              outputMissing={outputMissing}
              state={apps.state}
              error={apps.error}
              onState={apps.update}
            />
          )}
          {tab === 'device' && <DeviceTab audio={audio.audio} />}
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
