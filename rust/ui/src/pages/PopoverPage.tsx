import { useCallback, useEffect, useMemo, useState } from 'react'
import { AppWindow, ChevronRight, Settings, X } from 'lucide-react'
import { AppMark } from '@/components/AppMark'
import { CorrectionControls } from '@/components/CorrectionControls'
import { HeadroomMeter } from '@/components/Meters'
import { headroomDetail } from '@/components/headroomDetail'
import { ProfileChip } from '@/components/ProfileChip'
import { StatusBadge, type StatusTone } from '@/components/StatusBadge'
import { VolumeKnob } from '@/components/VolumeKnob'
import { Button } from '@/components/ui/button'
import { CorrectionProvider, useCorrection, useCorrectionStage } from '@/hooks/useCorrection'
import { useMasterVolume } from '@/hooks/useMasterVolume'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import * as api from '@/lib/api'
import { isTauri } from '@/lib/api'
import { formatAge, loadRoomProfile } from '@/lib/survey'
import { applyProfile, hidePopover, onTrayEvent, openMain, TRAY_EVENTS } from '@/popover/trayApi'
import type { CorrectionSnapshot, ProfileList, ProfileSummary } from '@/types'
import { cn } from '@/lib/utils'

/** Header status word (S-HOME-MAC-POPOVER microcopy). */
export function popoverStatus(
  outputMissing: boolean,
  running: boolean,
  starting: boolean,
): { label: string; tone: StatusTone } {
  if (outputMissing) return { label: 'Output missing', tone: 'danger' }
  if (starting) return { label: 'Starting…', tone: 'measuring' }
  if (running) return { label: 'Live', tone: 'live' }
  return { label: 'Processing off', tone: 'danger' }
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
    const onKeyDown = (event: KeyboardEvent) => {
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
      <PopoverPanel snapshot={correction.snapshot} />
    </CorrectionProvider>
  )
}

function useProfiles() {
  const [profiles, setProfiles] = useState<ProfileSummary[]>([])
  const [activeId, setActiveId] = useState<string>('')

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

  const select = useCallback(
    async (profile: ProfileSummary) => {
      setActiveId(profile.id)
      try {
        await applyProfile(profile.id)
      } finally {
        void load()
      }
    },
    [load],
  )

  return { profiles, activeId, select }
}

function PopoverPanel({ snapshot }: { snapshot: CorrectionSnapshot | null }) {
  const { enabled } = useCorrection()
  const master = useMasterVolume()
  const audio = useSystemAudio()
  const profiles = useProfiles()
  const room = useMemo(() => loadRoomProfile(), [])
  // Loaded without an active output (none connected, or no device backend).
  const outputMissing = master.writable && master.device === null
  const status = popoverStatus(outputMissing, audio.audio.running, audio.busy)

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
          'flex flex-col overflow-hidden text-foreground',
          // In the app the window is the panel: glass over the native material
          // (solid where there is none), rounded like the material's 12 px.
          isTauri
            ? 'nf-glass h-full w-full rounded-[12px]'
            : 'h-[520px] w-[360px] rounded-popover border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-overlay)] shadow-overlay',
        )}
        aria-label="Neutrafi menu-bar popover"
      >
        <div className="flex h-10 shrink-0 items-center gap-2 px-4">
          <AppMark size={14} />
          <span className="text-[12px] font-semibold">Neutrafi</span>
          <StatusBadge label={status.label} tone={status.tone} className="ml-auto" />
          <button
            type="button"
            aria-label="Open Neutrafi"
            title="Open Neutrafi"
            data-testid="popover-open-main"
            className="ml-1 inline-flex h-5 w-5 items-center justify-center rounded-chip text-[var(--nf-color-text-tertiary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
            onClick={() => void openMain()}
          >
            <AppWindow className="h-3 w-3" aria-hidden="true" />
          </button>
          <button
            type="button"
            aria-label="Close popover"
            className="inline-flex h-5 w-5 items-center justify-center rounded-chip text-[var(--nf-color-text-tertiary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
            onClick={() => void hidePopover()}
          >
            <X className="h-3 w-3" aria-hidden="true" />
          </button>
        </div>
        <div className="h-px bg-[var(--nf-color-border-subtle)]" />

        <div className="shrink-0 px-4 py-1.5">
          <ProfileChip
            activeId={profiles.activeId}
            profiles={profiles.profiles}
            onSelect={(profile) => void profiles.select(profile)}
            compact
            className="w-full [&>button]:w-full [&>button]:max-w-none [&>button]:justify-between"
          />
          <p
            className="mt-1 truncate font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]"
            data-testid="popover-output"
          >
            {outputMissing
              ? 'No output · choose one in Outputs'
              : master.device
                ? `${master.device.name} · ${master.mode === 'hardware' ? 'hardware' : 'software'} volume`
                : 'Reading output…'}
          </p>
        </div>
        <div className="h-px bg-[var(--nf-color-border-subtle)]" />

        <div className="flex min-h-0 flex-1 gap-2 px-4 pt-3">
          <div className="flex w-[160px] flex-col">
            <p className="nf-eyebrow">Master</p>
            <VolumeKnob
              value={master.value ?? 0}
              onChange={master.setValue}
              disabled={!master.writable || outputMissing}
              size="md"
              label=""
              ariaLabel="Master volume"
              hint=""
              className="mx-auto mt-0.5"
            />
            {master.reason && (
              <p className="mt-1 text-center text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                {master.reason}
              </p>
            )}
          </div>

          <div className="w-[160px]">
            <CorrectionControls compact profileLabel="speaker & room" />
            <hr className="my-2 border-[var(--nf-color-border-subtle)]" />
            <HeadroomMeter
              compact
              headroomDb={snapshot?.headroomDb ?? null}
              detail={headroomDetail(snapshot)}
            />
          </div>
        </div>

        <div className="mx-4 mb-2 mt-1.5 flex h-[38px] shrink-0 items-center gap-2 rounded-field border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-raised)] px-2.5">
          <ChevronRight className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
          <span className="min-w-0 flex-1 truncate text-[10px] font-semibold">
            {room ? `Re-verify this room (${formatAge(room.verifiedAt)})` : 'No room measured yet'}
          </span>
          <Button size="xs" onClick={() => void openMain('calibrate')}>
            Verify
          </Button>
        </div>

        <div className="flex h-12 shrink-0 items-center gap-2 border-t border-[var(--nf-color-border-subtle)] px-4">
          <ol className="flex items-center gap-1.5" aria-label="Signal path">
            {['Apps', 'Corr', 'Tone', 'Safe', 'Out'].map((stage, index) => (
              <li key={stage} className="flex items-center gap-1.5">
                <span
                  className={cn(
                    'h-1 w-1 rounded-full',
                    stage === 'Corr' && enabled
                      ? 'bg-[var(--accent)]'
                      : 'bg-[var(--nf-color-border-strong)]',
                  )}
                  aria-hidden="true"
                />
                <span
                  className={cn(
                    'font-mono text-[10px]',
                    stage === 'Corr'
                      ? 'text-[var(--nf-color-text-secondary)]'
                      : 'text-[var(--nf-color-text-tertiary)]',
                  )}
                >
                  {stage}
                </span>
                {index < 4 && (
                  <span
                    className="font-mono text-[10px] text-[var(--nf-color-border-strong)]"
                    aria-hidden="true"
                  >
                    ›
                  </span>
                )}
              </li>
            ))}
          </ol>
          <button
            type="button"
            aria-label="Popover settings"
            onClick={() => void openMain('settings')}
            className="ml-auto inline-flex h-6 w-6 items-center justify-center rounded-chip text-[var(--nf-color-text-tertiary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
          >
            <Settings className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>
    </div>
  )
}
