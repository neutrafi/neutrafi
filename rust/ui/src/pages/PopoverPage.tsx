import { useEffect, useMemo, useState } from 'react'
import { ChevronRight, Settings, X } from 'lucide-react'
import { AppMark } from '@/components/AppMark'
import { CorrectionControls, correctionStatusWord } from '@/components/CorrectionControls'
import { HeadroomMeter } from '@/components/Meters'
import { headroomDetail } from '@/components/headroomDetail'
import { ProfileChip } from '@/components/ProfileChip'
import { StatusBadge } from '@/components/StatusBadge'
import { VolumeKnob } from '@/components/VolumeKnob'
import { Button } from '@/components/ui/button'
import { CorrectionProvider, useCorrection, useCorrectionStage } from '@/hooks/useCorrection'
import { useMasterVolume } from '@/hooks/useMasterVolume'
import { DEFAULT_PROFILE_ID } from '@/lib/profiles'
import { formatAge, loadRoomProfile } from '@/lib/survey'
import type { CorrectionSnapshot } from '@/types'
import { cn } from '@/lib/utils'

export function PopoverPage() {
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

function PopoverPanel({ snapshot }: { snapshot: CorrectionSnapshot | null }) {
  const { bypassed, enabled } = useCorrection()
  const master = useMasterVolume()
  const room = useMemo(() => loadRoomProfile(), [])
  const [profileId, setProfileId] = useState(DEFAULT_PROFILE_ID)
  const status = correctionStatusWord(enabled, bypassed)
  const statusTone = bypassed ? 'bypassed' : enabled ? 'live' : 'danger'

  useEffect(() => {
    document.title = 'Neutrafi · popover'
  }, [])

  return (
    <div className="flex min-h-screen items-center justify-center bg-[var(--nf-color-surface-sunken)] p-6 max-[400px]:p-0">
      <div
        data-testid="dense-popover"
        className="flex h-[520px] w-[360px] flex-col overflow-hidden rounded-popover border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-overlay)] shadow-overlay"
        aria-label="Neutrafi menu-bar popover"
      >
        <div className="flex h-10 shrink-0 items-center gap-2 px-4">
          <AppMark size={14} />
          <span className="text-[12px] font-semibold">Neutrafi</span>
          <StatusBadge label={status} tone={statusTone} className="ml-auto" />
          <button
            type="button"
            aria-label="Close popover"
            className="ml-1 inline-flex h-5 w-5 items-center justify-center rounded-chip text-[var(--nf-color-text-tertiary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
            onClick={() => {
              window.location.href = '/'
            }}
          >
            <X className="h-3 w-3" aria-hidden="true" />
          </button>
        </div>
        <div className="h-px bg-[var(--nf-color-border-subtle)]" />

        <div className="shrink-0 px-4 py-1.5">
          <ProfileChip
            activeId={profileId}
            onSelect={(profile) => setProfileId(profile.id)}
            compact
            className="w-full [&>button]:w-full [&>button]:justify-between"
          />
        </div>
        <div className="h-px bg-[var(--nf-color-border-subtle)]" />

        <div className="flex flex-1 gap-2 px-4 pt-3">
          <div className="flex w-[160px] flex-col">
            <p className="nf-eyebrow">Master</p>
            <VolumeKnob
              value={master.value ?? 0}
              onChange={master.setValue}
              disabled={!master.writable}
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
          <Button
            size="xs"
            onClick={() => {
              window.location.href = '/calibrate'
            }}
          >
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
            onClick={() => {
              window.location.href = '/settings'
            }}
            className="ml-auto inline-flex h-6 w-6 items-center justify-center rounded-chip text-[var(--nf-color-text-tertiary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
          >
            <Settings className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>
    </div>
  )
}
