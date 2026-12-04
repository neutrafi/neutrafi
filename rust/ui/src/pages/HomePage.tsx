import { useMemo } from 'react'
import { Button } from '@/components/ui/button'
import { CorrectionControls, correctionStatusWord } from '@/components/CorrectionControls'
import { HeadroomMeter } from '@/components/Meters'
import { headroomDetail } from '@/components/headroomDetail'
import { ResponseCurve } from '@/components/ResponseCurve'
import { VolumeKnob } from '@/components/VolumeKnob'
import { useCorrection } from '@/hooks/useCorrection'
import { useMasterVolume } from '@/hooks/useMasterVolume'
import { formatAge, loadRoomProfile } from '@/lib/survey'
import { HomeSetupChecklist } from '@/onboarding/HomeSetupChecklist'
import { approximateResponse } from '@/lib/eq'
import { presetById, type TargetPresetId, type TargetValues } from '@/lib/target'
import type { AppTabId } from '@/components/TabBar'
import type { CorrectionSnapshot, GlobalEq, ResponsePoint } from '@/types'

interface HomePageProps {
  settings: GlobalEq
  correction: CorrectionSnapshot | null
  targetValues: TargetValues
  targetPoints: ResponsePoint[]
  targetPreset: TargetPresetId
  profileName: string
  profileMeta: string
  onTabChange: (tab: AppTabId) => void
  sampleRate: number
}

export function HomePage({
  settings,
  correction,
  targetValues,
  targetPoints,
  targetPreset,
  profileName,
  profileMeta,
  onTabChange,
  sampleRate,
}: HomePageProps) {
  const { enabled, bypassed } = useCorrection()

  // The curve is the response of the filters actually applied, drawn against the
  // target. It is not a room measurement; Home has none to show.
  const correctedPoints = useMemo<ResponsePoint[]>(
    () =>
      targetPoints.map((point) => ({
        hz: point.hz,
        db: approximateResponse(settings, point.hz),
      })),
    [targetPoints, settings],
  )
  const master = useMasterVolume()
  const room = useMemo(() => loadRoomProfile(), [])

  return (
    <div className="nf-page !py-4">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-[24px] font-semibold leading-8 tracking-[-0.03em]">Home</h1>
          <p className="mt-1 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {profileName} · {profileMeta} · {(sampleRate / 1000).toFixed(0)} kHz · {master.mode}{' '}
            volume
          </p>
        </div>
      </div>

      {/* Slot: top-of-page cards (e.g. setup checklist) mount here, above the grid. */}
      <HomeSetupChecklist />

      <div className="mt-4 grid gap-4 lg:grid-cols-[minmax(0,1fr)_384px]">
        <div className="flex min-w-0 flex-col gap-4">
          <section className="nf-card p-5" aria-labelledby="home-correction-title">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div>
                <h2
                  id="home-correction-title"
                  className="mt-1 text-[17px] font-semibold leading-6 tracking-[-0.01em]"
                >
                  {profileName}
                </h2>
                <p className="mt-0.5 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                  {profileMeta} · active profile
                </p>
              </div>
            </div>

            <div className="mt-4">
              <ResponseCurve
                settings={settings}
                response={correctedPoints}
                target={targetPoints}
                height={190}
                bypassed={bypassed}
                showLegend
                showNodes={false}
                ariaLabel="Applied filter response against the target"
              />
            </div>

            <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
              <span className="font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                Applied filter response · not a room measurement
              </span>
              <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                {correctionStatusWord(enabled, bypassed)}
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
              <h2 id="home-next-title" className="mt-1 text-[15px] font-semibold leading-5">
                {room ? 'Re-verify this room' : 'Measure this room'}
              </h2>
              <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                {room
                  ? `Last measured ${formatAge(room.verifiedAt)}. Verify again to confirm Correction still fits the room.`
                  : 'No room has been measured yet. Measure once to verify Correction against the room.'}
              </p>
              <div className="mt-3 flex items-center gap-2">
                <Button size="sm" onClick={() => onTabChange('calibrate')}>
                  Verify now
                </Button>
              </div>
            </section>
          </div>
        </div>

        <section className="nf-card flex min-w-0 flex-col p-4" aria-labelledby="home-master-title">
          <div className="flex items-center justify-between gap-2">
            <p className="nf-eyebrow" id="home-master-title">
              Master volume
            </p>
            <span
              className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]"
              data-testid="master-volume-mode"
            >
              {master.mode === 'software' ? 'Software' : 'Hardware'}
            </span>
          </div>
          <div className="mt-2 flex flex-wrap items-center justify-between gap-4">
            <VolumeKnob
              value={master.value ?? 0}
              onChange={master.setValue}
              disabled={!master.writable}
              size="lg"
              label=""
              ariaLabel="Master volume"
              hint=""
              className="mx-auto"
              dialClassName="w-[188px]"
            />
          </div>
          {master.reason && (
            <p className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
              {master.reason}
            </p>
          )}

          <hr className="my-3 border-[var(--nf-color-border-subtle)]" />

          <CorrectionControls profileLabel={profileName} />

          <hr className="my-3 border-[var(--nf-color-border-subtle)]" />

          <HeadroomMeter headroomDb={correction?.headroomDb ?? null} detail={headroomDetail(correction)} />
        </section>
      </div>
    </div>
  )
}
