import { useEffect, useState } from 'react'
import { AppMark } from '@/components/AppMark'
import { StatusBadge, type StatusTone } from '@/components/StatusBadge'
import { useAppsState } from '@/hooks/useAppsState'
import { useClipped } from '@/hooks/useClip'
import { CorrectionProvider, useCorrection, useCorrectionStage } from '@/hooks/useCorrection'
import { useMasterVolume } from '@/hooks/useMasterVolume'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { isTauri } from '@/lib/api'
import { switchStatus } from '@/lib/switchStatus'
import { eqPlays, litStages, SIGNAL_STAGES } from '@/lib/signalStages'
import { cn } from '@/lib/utils'
import { AppWindowIcon, CloseIcon, SettingsIcon } from '@/popover/icons'
import { hidePopover, onTrayEvent, openMain, TRAY_EVENTS } from '@/popover/trayApi'
import type { CorrectionSnapshot } from '@/types'
import { AppsTab } from './popover/AppsTab'
import { DeviceTab } from './popover/DeviceTab'
import { PopoverTabs, type PopoverTab } from './popover/PopoverTabs'
import { SoundTab } from './popover/SoundTab'

/**
 * Header status (S-HOME-MAC-POPOVER microcopy, GLOSSARY status words).
 * Clip (the output reached 0 dBFS in the last ~2 s) outranks bypass and live.
 */
export function popoverStatus(
  state: Parameters<typeof switchStatus>[0],
  { outputMissing = false, starting = false, clipped = false } = {},
): { label: string; tone: StatusTone } {
  if (outputMissing) return { label: 'Output missing', tone: 'danger' }
  if (state.running && starting) return { label: 'Starting…', tone: 'measuring' }
  if (state.running && clipped) return { label: 'Clip', tone: 'danger' }
  return switchStatus(state)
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
      correctionName={correction.snapshot?.correctionName}
      eqPlays={correction.snapshot ? eqPlays(correction.snapshot) : false}
      error={correction.error}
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
  const stage = useCorrection()
  const master = useMasterVolume()
  const audio = useSystemAudio()
  const apps = useAppsState()
  const clipped = useClipped()
  const [tab, setTab] = useState<PopoverTab>('sound')
  // Loaded without an active output (none connected, or no device backend).
  const outputMissing = master.loaded && master.device === null
  const running = audio.audio.running
  const status = popoverStatus(
    {
      ...stage,
      running,
      faulted: audio.audio.correctionFaulted === true,
      steppedAside: audio.audio.steppedAside === true,
    },
    { outputMissing, starting: audio.busy, clipped },
  )
  const lit = litStages(running && !outputMissing, correction, apps.state)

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
          <StatusBadge
            label={status.label}
            tone={status.tone}
            className="ml-auto min-w-0 max-w-[210px]"
          />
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
