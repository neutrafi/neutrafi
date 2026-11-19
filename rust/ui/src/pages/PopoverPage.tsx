import { useEffect, useMemo, useState } from 'react'
import { ChevronRight, Settings, X } from 'lucide-react'
import { AppMark } from '@/components/AppMark'
import { CorrectionControls } from '@/components/CorrectionControls'
import { HeadroomMeter, StereoMeter } from '@/components/Meters'
import { ProfileChip } from '@/components/ProfileChip'
import { StatusBadge } from '@/components/StatusBadge'
import { VolumeKnob } from '@/components/VolumeKnob'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import { CorrectionProvider, useCorrection, useCorrectionStage } from '@/hooks/useCorrection'
import { DEFAULT_PROFILE_ID } from '@/lib/profiles'
import { cn } from '@/lib/utils'

const SPECTRUM_BARS = [
  22, 28, 26, 34, 42, 38, 48, 56, 52, 60, 66, 58, 54, 62, 70, 64, 58, 52, 46, 50, 44, 40, 36, 34,
  30, 28, 26, 24, 22, 20, 18, 16,
]

export function PopoverPage() {
  const correction = useCorrectionStage()
  return (
    <CorrectionProvider
      enabled={correction.snapshot?.settings.enabled ?? false}
      bypassed={correction.snapshot?.bypassed ?? false}
      onEnabledChange={correction.setEnabled}
      onBypassChange={correction.setBypass}
    >
      <PopoverPanel />
    </CorrectionProvider>
  )
}

function PopoverPanel() {
  const { bypassed, enabled } = useCorrection()
  const [volume, setVolume] = useState(68)
  const [bass, setBass] = useState(2)
  const [tilt, setTilt] = useState(-6)
  const [profileId, setProfileId] = useState(DEFAULT_PROFILE_ID)
  const status = bypassed ? 'Bypassed' : enabled ? 'Corrected' : 'Correction off'
  const statusTone = bypassed ? 'bypassed' : enabled ? 'live' : 'danger'

  useEffect(() => {
    document.title = 'Neutrafi · popover'
  }, [])

  return (
    <div className="flex min-h-screen items-center justify-center bg-[var(--nf-color-surface-sunken)] p-6">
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

        <div className="flex h-[258px] gap-2 px-4 pt-2">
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
            <StereoMeter className="mt-1 items-center" height={56} />
          </div>

          <div className="w-[160px]">
            <CorrectionControls compact profileLabel="speaker & room" />
            <hr className="my-2 border-[var(--nf-color-border-subtle)]" />
            <HeadroomMeter compact />
            <div className="mt-2">
              <div className="flex items-baseline justify-between gap-2">
                <span className="nf-eyebrow">Bass</span>
                <span className="font-mono text-[9px] tabular-nums">+{bass.toFixed(1)} dB</span>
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
                <span className="font-mono text-[9px] tabular-nums">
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
              className="mt-2 text-left text-[9px] text-[var(--accent)] hover:underline"
            >
              Advanced: software level
            </button>
          </div>
        </div>

        <div className="shrink-0 px-4 pt-1.5">
          <MiniSpectrum disabled={bypassed} />
        </div>

        <div className="mx-4 mt-1.5 flex h-[38px] shrink-0 items-center gap-2 rounded-field border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-raised)] px-2.5">
          <ChevronRight className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
          <span className="min-w-0 flex-1 truncate text-[10px] font-semibold">
            Re-verify this room (41 days)
          </span>
          <Button size="xs">Verify</Button>
        </div>

        <div className="mt-auto flex h-12 shrink-0 items-center gap-2 border-t border-[var(--nf-color-border-subtle)] px-4">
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
                    'font-mono text-[8px]',
                    stage === 'Corr'
                      ? 'text-[var(--nf-color-text-secondary)]'
                      : 'text-[var(--nf-color-text-tertiary)]',
                  )}
                >
                  {stage}
                </span>
                {index < 4 && (
                  <span
                    className="font-mono text-[8px] text-[var(--nf-color-border-strong)]"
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

function MiniSpectrum({ disabled }: { disabled: boolean }) {
  const bars = useMemo(() => SPECTRUM_BARS, [])
  return (
    <div
      className={cn(
        'rounded-field border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-chart-canvas)] px-2 pb-1.5 pt-1',
        disabled && 'opacity-50',
      )}
    >
      <div className="flex h-[42px] items-end gap-[2px]" aria-hidden="true">
        {bars.map((height, index) => (
          <span key={index} className="nf-spectrum-bar flex-1" style={{ height: `${height}%` }} />
        ))}
      </div>
      <div className="flex justify-between font-mono text-[7px] text-[var(--nf-color-chart-axis-label)]">
        <span>20</span>
        <span>100</span>
        <span>1k</span>
        <span>10k</span>
        <span>20k</span>
      </div>
      <span className="sr-only">Spectrum preview from 20 Hz to 20 kHz</span>
    </div>
  )
}
