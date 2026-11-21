import { useEffect, useState } from 'react'
import { ChevronRight, Settings, X } from 'lucide-react'
import { AppMark } from '@/components/AppMark'
import { CorrectionControls, correctionStatusWord } from '@/components/CorrectionControls'
import { HeadroomMeter, StereoMeter } from '@/components/Meters'
import { ProfileChip } from '@/components/ProfileChip'
import { StatusBadge } from '@/components/StatusBadge'
import { VolumeKnob } from '@/components/VolumeKnob'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import { CorrectionProvider, useCorrection, useCorrectionStage } from '@/hooks/useCorrection'
import { DEFAULT_PROFILE_ID } from '@/lib/profiles'
import { cn } from '@/lib/utils'

export function PopoverPage() {
  const correction = useCorrectionStage()
  return (
    <CorrectionProvider
      enabled={correction.snapshot?.settings.enabled ?? false}
      bypassed={correction.snapshot?.bypassed ?? false}
      headroomDb={correction.snapshot?.headroomDb ?? null}
      onEnabledChange={correction.setEnabled}
      onBypassChange={correction.setBypass}
    >
      <PopoverPanel />
    </CorrectionProvider>
  )
}

function PopoverPanel() {
  const { bypassed, enabled, headroomDb } = useCorrection()
  const [volume, setVolume] = useState(68)
  const [bass, setBass] = useState(2)
  const [tilt, setTilt] = useState(-6)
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
              value={volume}
              onChange={setVolume}
              size="md"
              label=""
              ariaLabel="Master volume"
              hint=""
              className="mx-auto mt-0.5"
            />
            <StereoMeter className="mt-2 items-center" height={64} />
          </div>

          <div className="w-[160px]">
            <CorrectionControls compact profileLabel="speaker & room" />
            <hr className="my-2 border-[var(--nf-color-border-subtle)]" />
            <HeadroomMeter compact headroomDb={headroomDb} />
            <div className="mt-2">
              <div className="flex items-baseline justify-between gap-2">
                <span className="nf-eyebrow">Bass</span>
                <span className="font-mono text-[10px] tabular-nums">+{bass.toFixed(1)} dB</span>
              </div>
              <Slider
                min={0}
                max={12}
                step={0.5}
                value={[bass]}
                onValueChange={([next]) => setBass(next)}
                thumbLabel="Bass"
                className="mt-1.5"
              />
            </div>
            <div className="mt-2">
              <div className="flex items-baseline justify-between gap-2">
                <span className="nf-eyebrow">Tilt</span>
                <span className="font-mono text-[10px] tabular-nums">
                  −{Math.abs(tilt).toFixed(1)} dB/oct
                </span>
              </div>
              <Slider
                min={-9}
                max={0}
                step={0.5}
                value={[tilt]}
                onValueChange={([next]) => setTilt(next)}
                thumbLabel="Tilt"
                className="mt-1.5"
              />
            </div>
            <button
              type="button"
              className="mt-2 text-left text-[10px] text-[var(--accent)] hover:underline"
            >
              Advanced: software level
            </button>
          </div>
        </div>

        <div className="mx-4 mb-2 mt-1.5 flex h-[38px] shrink-0 items-center gap-2 rounded-field border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-raised)] px-2.5">
          <ChevronRight className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
          <span className="min-w-0 flex-1 truncate text-[10px] font-semibold">
            Re-verify this room (41 days)
          </span>
          <Button size="xs">Verify</Button>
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
                      : stage === 'Apps'
                        ? 'bg-[var(--nf-color-feedback-live)]'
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
            className="ml-auto inline-flex h-6 w-6 items-center justify-center rounded-chip text-[var(--nf-color-text-tertiary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
          >
            <Settings className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>
    </div>
  )
}
