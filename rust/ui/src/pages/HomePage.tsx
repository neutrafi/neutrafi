import { useMemo } from 'react'
import { Button } from '@/components/ui/button'
import { CorrectionControls } from '@/components/CorrectionControls'
import { HeadroomMeter, StereoMeter } from '@/components/Meters'
import { ResponseCurve } from '@/components/ResponseCurve'
import { VolumeKnob } from '@/components/VolumeKnob'
import { useCorrection } from '@/hooks/useCorrection'
import { approximateResponse } from '@/lib/eq'
import { presetById, type TargetPresetId, type TargetValues } from '@/lib/target'
import type { AppTabId } from '@/components/TabBar'
import type { GlobalEq, ResponsePoint } from '@/types'

interface HomePageProps {
  settings: GlobalEq
  volume: number
  onVolumeChange: (value: number) => void
  targetValues: TargetValues
  targetPoints: ResponsePoint[]
  targetPreset: TargetPresetId
  profileName: string
  profileMeta: string
  onTabChange: (tab: AppTabId) => void
  sampleRate: number
}

function measuredError(hz: number): number {
  const log = Math.log10(hz)
  return (
    1.6 * Math.exp(-(((log - Math.log10(58)) / 0.14) ** 2)) -
    0.9 * Math.exp(-(((log - Math.log10(1300)) / 0.18) ** 2)) +
    0.5 * Math.exp(-(((log - Math.log10(7200)) / 0.2) ** 2))
  )
}

export function HomePage({
  settings,
  volume,
  onVolumeChange,
  targetValues,
  targetPoints,
  targetPreset,
  profileName,
  profileMeta,
  onTabChange,
  sampleRate,
}: HomePageProps) {
  const { enabled, bypassed, releaseBypass, latchBypass } = useCorrection()

  const measuredPoints = useMemo<ResponsePoint[]>(
    () => targetPoints.map((point) => ({ hz: point.hz, db: point.db + measuredError(point.hz) })),
    [targetPoints],
  )
  const correctedPoints = useMemo<ResponsePoint[]>(
    () =>
      measuredPoints.map((point) => ({
        hz: point.hz,
        db: point.db + approximateResponse(settings, point.hz),
      })),
    [measuredPoints, settings],
  )

  return (
    <div className="nf-page">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Home</h1>
          <p className="mt-1 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {profileName} · {profileMeta} · {(sampleRate / 1000).toFixed(0)} kHz · hardware volume
          </p>
        </div>
        <div className="flex items-center gap-2">
          <Button
            variant="secondary"
            size="sm"
            aria-pressed={bypassed}
            onClick={() => (bypassed ? releaseBypass() : latchBypass())}
            disabled={!enabled}
          >
            A/B
          </Button>
          <Button size="sm" onClick={() => onTabChange('calibrate')}>
            Verify now
          </Button>
        </div>
      </div>

      <div className="mt-5 grid gap-5 lg:grid-cols-[minmax(0,1fr)_384px]">
        <div className="flex min-w-0 flex-col gap-4">
          <section className="nf-card p-5" aria-labelledby="home-correction-title">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div>
                <p className="nf-eyebrow text-[var(--accent)]">Correction</p>
                <h2
                  id="home-correction-title"
                  className="mt-1 text-[17px] font-semibold leading-6 tracking-[-0.01em]"
                >
                  {profileName}
                </h2>
                <p className="mt-0.5 font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
                  {profileMeta} · active profile
                </p>
              </div>
              <div className="flex items-center gap-2">
                <span className="nf-keycap">B</span>
                <span className="text-[10px] text-[var(--nf-color-text-tertiary)]">bypass</span>
              </div>
            </div>

            <div className="mt-4">
              <ResponseCurve
                settings={settings}
                response={correctedPoints}
                target={targetPoints}
                measured={measuredPoints}
                height={216}
                bypassed={bypassed}
                showLegend
                showNodes={false}
                ariaLabel="Correction response: measured, target and corrected"
              />
            </div>

            <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
              <span className="font-mono text-[9px] text-[var(--nf-color-text-secondary)]">
                ±2.0 dB · 45 Hz–16 kHz
              </span>
              <span className="font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
                {bypassed ? 'Bypassed' : enabled ? 'Correction active' : 'Correction off'}
              </span>
            </div>
          </section>

          <div className="grid gap-4 sm:grid-cols-2">
            <section className="nf-card p-4" aria-labelledby="home-target-title">
              <p className="nf-eyebrow">Target</p>
              <h2 id="home-target-title" className="mt-1 text-[15px] font-semibold leading-5">
                {presetById(targetPreset).name}
              </h2>
              <dl className="mt-3 space-y-1.5">
                {[
                  ['Bass', `+${targetValues.bassDb.toFixed(1)} dB`],
                  ['Tilt', `−${Math.abs(targetValues.tiltDb).toFixed(1)} dB @ 20k`],
                  ['Treble', `${targetValues.trebleDb.toFixed(1)} dB`],
                ].map(([label, value]) => (
                  <div key={label} className="flex items-baseline justify-between gap-2">
                    <dt className="text-[11px] text-[var(--nf-color-text-secondary)]">{label}</dt>
                    <dd className="font-mono text-[10px] tabular-nums text-foreground">{value}</dd>
                  </div>
                ))}
              </dl>
              <button
                type="button"
                className="mt-3 text-[11px] font-medium text-[var(--accent)] hover:underline"
                onClick={() => onTabChange('sound')}
              >
                Fine tune
              </button>
            </section>

            <section className="nf-card p-4" aria-labelledby="home-next-title">
              <p className="nf-eyebrow">Next step</p>
              <h2 id="home-next-title" className="mt-1 text-[15px] font-semibold leading-5">
                Re-verify this room
              </h2>
              <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                41 days since the last sweep. A fresh check keeps the correction honest.
              </p>
              <div className="mt-3 flex items-center gap-2">
                <Button size="sm" onClick={() => onTabChange('calibrate')}>
                  Verify now
                </Button>
                <span className="nf-keycap" aria-hidden="true">
                  V
                </span>
              </div>
            </section>
          </div>
        </div>

        <section className="nf-card flex min-w-0 flex-col p-5" aria-labelledby="home-master-title">
          <p className="nf-eyebrow" id="home-master-title">
            Master volume
          </p>
          <div className="mt-2 flex flex-wrap items-center justify-between gap-4">
            <VolumeKnob
              value={volume}
              onChange={onVolumeChange}
              size="lg"
              label=""
              ariaLabel="Master volume"
              className="mx-auto"
            />
            <StereoMeter className="mx-auto lg:mx-0" />
          </div>

          <hr className="my-4 border-[var(--nf-color-border-subtle)]" />

          <CorrectionControls profileLabel={profileName} />

          <hr className="my-4 border-[var(--nf-color-border-subtle)]" />

          <HeadroomMeter />

          <button
            type="button"
            className="mt-3 self-start text-[10px] text-[var(--accent)] hover:underline"
          >
            Advanced: software level
          </button>
        </section>
      </div>
    </div>
  )
}
