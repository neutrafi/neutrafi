import { AudioWaveform, CircleAlert } from 'lucide-react'
import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import { MainSwitchControls } from '@/components/MainSwitchControls'
import { HeadroomMeter } from '@/components/Meters'
import { headroomDetail } from '@/components/headroomDetail'
import { ResponseCurve } from '@/components/ResponseCurve'
import { EffectSetupNotice } from '@/components/EffectSetupNotice'
import { VolumeKeysNotice } from '@/components/VolumeKeysNotice'
import { VolumeKnob } from '@/components/VolumeKnob'
import { useCorrection } from '@/hooks/useCorrection'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { useMasterVolume } from '@/hooks/useMasterVolume'
import { useOutputView } from '@/hooks/useOutputView'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { switchStatus } from '@/lib/switchStatus'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'
import { formatAge, loadRoomProfile } from '@/lib/survey'
import { HomeSetupChecklist } from '@/onboarding/HomeSetupChecklist'
import { calibrateActionPath, navigateTo } from '@/onboarding/navigation'
import { approximateResponse, responseFrequencies } from '@/lib/eq'
import { GRAPH } from '@/lib/eqGraph'
import {
  isReminderDue,
  measuredAtFromProfile,
  readSnoozedUntil,
  useReminderMonths,
  snoozeReminder,
  wholeMonthsBetween,
} from '@/lib/reminder'
import { roomTargetName } from '@/lib/roomTargets'
import { presetById, targetResponseDb, type TargetPresetId, type TargetValues } from '@/lib/target'
import { volumePathLabel } from '@/lib/volumeApi'
import { cn } from '@/lib/utils'
import type { AppTabId } from '@/components/TabBar'
import type {
  CorrectionSettings,
  CorrectionSnapshot,
  GlobalEq,
  Profile,
  ResponsePoint,
} from '@/types'

interface HomePageProps {
  /** The sound of the output on screen, which need not be the one that plays. */
  settings: GlobalEq
  correction: CorrectionSnapshot | null
  /** What plays now, for the volume card. Left out, it is what is on screen. */
  playing?: CorrectionSnapshot | null
  targetValues: TargetValues
  targetPoints: ResponsePoint[]
  targetPreset: TargetPresetId
  profileName: string
  profileMeta: string
  /** The profile that holds the correction on screen. */
  profile?: Profile | null
  onTabChange: (tab: AppTabId) => void
}

/** 28-liquid-glass card eyebrow: small, bold, accent-tinted (AA-safe focus shade). */
const EYEBROW = 'text-[11.5px] font-bold leading-[14px] tracking-[0.2px] text-[var(--accent-focus)]'
const VOLUME_PATHS = ['USB', 'Hardware', 'Software'] as const

function signed(value: number): string {
  return `${value > 0 ? '+' : value < 0 ? '−' : ''}${Math.abs(value).toFixed(1)}`
}

function formatFrequency(hz: number): string {
  return hz < 1000 ? `${Math.round(hz)} Hz` : `${(hz / 1000).toFixed(hz < 10000 ? 1 : 0)} kHz`
}

/**
 * What the chain plays while Neutrafi is on, drawn against the target: the
 * filters of the correction, the target itself where it is a layer of its own,
 * and the EQ tab's. A filter response, not a room measurement; Home has none to
 * show. A filter for one side counts for that side only, and the curve is the
 * average of left and right.
 */
export function appliedResponse(
  settings: GlobalEq,
  correction: CorrectionSettings | null,
  target: TargetValues | null = null,
): ResponsePoint[] {
  const filters: GlobalEq = {
    enabled: true,
    preampDb: 0,
    graphic: { ...settings.graphic, enabled: false },
    parametric: { enabled: true, bands: correction?.bands ?? [] },
  }
  return responseFrequencies().map((hz) => {
    const side = (channel: 'left' | 'right') =>
      approximateResponse(settings, hz, channel) + approximateResponse(filters, hz, channel)
    const db = (side('left') + side('right')) / 2 + (target ? targetResponseDb(hz, target) : 0)
    return { hz, db }
  })
}

/** The largest cut or boost the applied filters make, or null when it is under 1 dB. */
export function largestCorrection(points: ResponsePoint[]): ResponsePoint | null {
  let largest: ResponsePoint | null = null
  for (const point of points) {
    if (!largest || Math.abs(point.db) > Math.abs(largest.db)) largest = point
  }
  return largest && Math.abs(largest.db) >= 1 ? largest : null
}

/** What bends the curve, so an EQ over a flat correction is not called one. */
export function curveName(
  settings: GlobalEq,
  correction: CorrectionSettings | null,
  target: TargetValues | null = null,
): string {
  const bends = (points: ResponsePoint[]) => points.some((point) => Math.abs(point.db) >= 0.05)
  const eq = bends(appliedResponse(settings, null))
  const corrects = bends(appliedResponse({ ...settings, enabled: false }, correction, target))
  if (!eq) return 'Correction'
  return corrects ? 'Correction + EQ' : 'EQ'
}

/** Height of a flex-grown box, so the canvas fills whatever the card leaves it. */
function useBoxHeight<T extends HTMLElement>(fallback: number) {
  const ref = useRef<T>(null)
  const [height, setHeight] = useState(0)
  useLayoutEffect(() => {
    const element = ref.current
    if (!element || typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(([entry]) =>
      setHeight(Math.round(entry.contentRect.height)),
    )
    observer.observe(element)
    return () => observer.disconnect()
  }, [])
  return [ref, height || fallback] as const
}

export function HomePage({
  settings,
  correction,
  playing = correction,
  targetValues,
  targetPoints,
  targetPreset,
  profileName,
  profileMeta,
  profile = null,
  onTabChange,
}: HomePageProps) {
  const stage = useCorrection()
  const { live, shown } = useOutputView()
  const { audio } = useSystemAudio()
  // Laid over the chart of filters that are not in the sound now.
  const notApplied =
    live && (!stage.enabled || stage.bypassed)
      ? switchStatus({ ...stage, running: true }).label
      : undefined
  const canMeasure = useHostPermissions()?.roomMeasurement !== false

  // A room correction is designed to a target of its own, so the target of the
  // output is not in its sound.
  const roomTarget = profile ? roomTargetName(profile) : null
  const [correctedPoints, curve] = useMemo(() => {
    const layers = [
      settings,
      correction?.settings ?? null,
      correction?.settings.source === 'room' ? null : targetValues,
    ] as const
    return [appliedResponse(...layers), curveName(...layers)]
  }, [settings, correction, targetValues])
  const marker = notApplied ? null : largestCorrection(correctedPoints)
  const master = useMasterVolume()
  const shownId = shown?.id
  const correctionId = shown?.sound.correction
  const room = useMemo(
    () =>
      loadRoomProfile(
        correctionId === undefined ? null : { id: shownId, correction: correctionId },
      ),
    [correctionId, shownId],
  )
  const roomOk = room !== null && !room.stale
  const [chartBox, chartHeight] = useBoxHeight<HTMLDivElement>(220)
  const activePath = volumePathLabel(master.path)

  return (
    // Design gutter is 24 px (20 px in compact density, as .nf-page).
    <div className="nf-page h-full !px-6 !py-4 [[data-density=compact]_&]:!px-5">
      <h1 className="sr-only">Home</h1>

      {/* Above the fold: the 28-liquid-glass Home window, filling the view. */}
      <div className="grid min-h-full gap-4 md:grid-cols-[minmax(0,1fr)_clamp(300px,33vw,372px)] md:gap-x-5">
        <div className="flex min-w-0 flex-col gap-4">
          <HomeSetupChecklist />

          <EffectSetupNotice />

          <VolumeKeysNotice ownVolume={activePath !== 'Software'} />

          <ReMeasureNotice profile={profile} onMeasureAgain={() => onTabChange('calibrate')} />

          <section
            className="nf-card flex min-h-[300px] flex-1 flex-col p-5"
            aria-labelledby="home-correction-title"
          >
            <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
              <div className="min-w-0">
                <p className={EYEBROW}>Correction</p>
                <h2
                  id="home-correction-title"
                  className="mt-1 text-[20px] font-semibold leading-6 tracking-[-0.01em]"
                >
                  {profileName}
                </h2>
                <p className="mt-1 text-[12.5px] leading-4 text-[var(--nf-color-text-secondary)]">
                  {profileMeta} ·{' '}
                  {audio.running && live && !notApplied
                    ? 'applied filters'
                    : 'filters, not applied now'}
                  , not a room measurement
                </p>
                {/* The dashed curve's values; opens EQ to fine tune them. */}
                <button
                  type="button"
                  onClick={() => onTabChange('sound')}
                  title="Fine tune the target in EQ"
                  className="mt-1 max-w-full truncate text-left text-[12px] leading-4 tabular-nums text-[var(--nf-color-text-tertiary)] hover:text-foreground hover:underline"
                >
                  {roomTarget
                    ? `${roomTarget} target, designed into this correction`
                    : `${presetById(targetPreset).name} target · bass ${signed(targetValues.bassDb)} dB · tilt ${signed(targetValues.tiltDb)} dB · treble ${signed(targetValues.trebleDb)} dB`}
                </button>
              </div>
              <ul className="mt-1.5 flex items-center gap-[18px] text-[12px] leading-4 text-[var(--nf-color-text-secondary)]">
                {!roomTarget && targetPoints.length > 0 && (
                  <li className="flex items-center gap-2">
                    <span
                      className="h-[1.5px] w-[18px] bg-[var(--nf-color-chart-series-target)]"
                      aria-hidden="true"
                    />
                    Target
                  </li>
                )}
                <li className="flex items-center gap-2">
                  <span
                    className="h-[3px] w-[18px] rounded-full bg-[var(--nf-color-chart-series-corrected)] shadow-[0_0_6px_var(--nf-glow)]"
                    aria-hidden="true"
                  />
                  {curve}
                </li>
              </ul>
            </div>

            {correction?.correctionError && (
              <p role="alert" className="nf-note mt-3" data-tone="danger">
                <CircleAlert aria-hidden="true" />
                {profileName} is left out of the sound: {correction.correctionError}
              </p>
            )}

            <div ref={chartBox} className="relative -mr-3 ml-1 mt-3 min-h-[160px] flex-1">
              <div className="absolute inset-0">
                <ResponseCurve
                  response={correctedPoints}
                  target={roomTarget ? undefined : targetPoints}
                  height={chartHeight}
                  overlay={notApplied}
                  showNodes={false}
                  ariaLabel="Filter response against the target"
                >
                  {marker && <CurveMarker point={marker} />}
                </ResponseCurve>
              </div>
            </div>

            {/* Room strip (28-liquid-glass popover): verification lives with the curve. */}
            <div
              className={cn(
                'mt-3 flex items-center gap-3 rounded-[16px] border py-2.5 pl-3.5 pr-2.5 shadow-[inset_0_1px_0_var(--nf-glass-spec)]',
                roomOk
                  ? 'border-[var(--nf-glass-rim)] bg-[color-mix(in_srgb,var(--nf-color-text-primary)_4%,transparent)]'
                  : 'nf-home-warn',
              )}
              data-testid="home-room-strip"
            >
              <AudioWaveform
                className={cn(
                  'h-5 w-5 shrink-0',
                  roomOk
                    ? 'text-[var(--nf-color-text-secondary)]'
                    : 'text-[var(--nf-color-feedback-warning)]',
                )}
                aria-hidden="true"
              />
              <p className="min-w-0 flex-1 text-[13px] font-medium leading-4">
                {!room
                  ? 'No room measured yet'
                  : room.stale
                    ? `Room check failed ${formatAge(room.verifiedAt)}`
                    : `Room ${room.rmsDb === null ? 'measured' : 'verified'} ${formatAge(room.verifiedAt)}`}
              </p>
              <Button
                className="shrink-0"
                disabled={!canMeasure}
                onClick={() => navigateTo('calibrate', undefined, calibrateActionPath(room))}
              >
                {room ? 'Verify' : 'Measure'}
              </Button>
            </div>
            {!canMeasure && (
              <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                {ROOM_MEASUREMENT_UNAVAILABLE}
              </p>
            )}
          </section>
        </div>

        <section
          className="nf-card flex min-w-0 flex-col p-5"
          aria-labelledby="home-master-title"
          data-testid="master-volume-card"
        >
          <div className="flex items-start justify-between gap-3">
            <div className="min-w-0">
              <h2
                id="home-master-title"
                className="whitespace-nowrap text-[13px] font-semibold leading-5"
              >
                Master volume
              </h2>
              <p className="truncate text-[12.5px] leading-4 text-[var(--nf-color-text-secondary)]">
                {master.output?.name ??
                  (master.outputError !== null
                    ? "Couldn't load outputs"
                    : master.loaded
                      ? 'No active output'
                      : ' ')}
              </p>
            </div>
            {/* Which volume the knob drives; an indicator, the backend picks the path. */}
            <div
              className="nf-segmented shrink-0 !gap-0"
              data-testid="master-volume-mode"
              data-path={activePath}
            >
              <span className="sr-only">Volume path: {activePath}</span>
              {VOLUME_PATHS.map((label) => (
                <span
                  key={label}
                  aria-hidden="true"
                  className={cn(
                    // Tighter below 1128 px, where the card is under its 372 px design width.
                    'rounded-full px-[9px] py-1 text-[11px] leading-[14px] max-[1127px]:px-1.5',
                    label === activePath
                      ? 'bg-[linear-gradient(180deg,var(--nf-glass-selected-top),var(--nf-glass-selected-bottom))] font-semibold text-foreground shadow-[inset_0_1px_0_var(--nf-glass-spec),var(--nf-shadow-1)]'
                      : 'font-medium text-[var(--nf-color-text-secondary)]',
                  )}
                >
                  {label}
                </span>
              ))}
            </div>
          </div>

          <div className="flex flex-1 flex-col items-center justify-center py-4">
            <VolumeKnob
              key={master.deviceId}
              value={master.value ?? 0}
              onChange={master.setValue}
              disabled={!master.writable}
              size="lg"
              label=""
              ariaLabel="Master volume"
              hint=""
              dialClassName="w-[clamp(168px,calc(100vh-570px),236px)]"
            />
            {master.muted && (
              <div className="mt-1 flex items-center gap-2">
                <span className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  Muted
                </span>
                <Button size="sm" variant="secondary" onClick={master.toggleMute}>
                  Unmute
                </Button>
              </div>
            )}
            {master.reason && (
              <p className="mt-1 max-w-[260px] text-center text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                {master.reason}
              </p>
            )}
            {master.writeError && (
              <p
                role="alert"
                className="mt-1 max-w-[260px] text-center text-[11px] leading-[14px] text-[var(--nf-color-feedback-warning)]"
              >
                {master.writeError}
              </p>
            )}
          </div>

          <div className="border-t border-[var(--nf-color-border-subtle)] pt-5">
            <MainSwitchControls />
          </div>

          <HeadroomMeter
            className="mt-6"
            headroomDb={playing?.headroomDb ?? null}
            detail={headroomDetail(playing)}
          />
        </section>
      </div>
    </div>
  )
}

const monthsText = (months: number) => (months === 1 ? '1 month' : `${months} months`)

/**
 * Time-based reminder to measure the room again. The due date comes from the
 * profile's measurement date alone; it never listens to the room.
 */
export function ReMeasureNotice({
  profile,
  onMeasureAgain,
}: {
  profile: Profile | null
  onMeasureAgain: () => void
}) {
  const canMeasure = useHostPermissions()?.roomMeasurement !== false
  const [dismissed, setDismissed] = useState(false)
  const [reminderMonths] = useReminderMonths()
  const measuredAt = profile ? measuredAtFromProfile(profile) : null
  const now = new Date()
  const snoozedUntil = readSnoozedUntil()
  const snoozed = snoozedUntil !== null && snoozedUntil.getTime() > now.getTime()
  if (!profile || !measuredAt || dismissed || snoozed) return null
  if (!isReminderDue(now, measuredAt, reminderMonths)) return null
  return (
    <div
      role="status"
      className="nf-notice flex items-center gap-3 px-3.5 py-2.5"
      data-testid="re-measure-notice"
    >
      <p className="min-w-0 flex-1 text-[12px] leading-[18px]">
        {`It has been ${monthsText(wholeMonthsBetween(measuredAt, now))} since you measured ${profile.name}. Rooms and speakers drift.`}
      </p>
      <Button size="sm" disabled={!canMeasure} onClick={onMeasureAgain}>
        Measure again
      </Button>
      <Button
        size="sm"
        variant="ghost"
        onClick={() => {
          snoozeReminder(new Date())
          setDismissed(true)
        }}
      >
        Later
      </Button>
    </div>
  )
}

/** Inspect marker on the largest correction (design 28 drawGraphCard). */
function CurveMarker({ point }: { point: ResponsePoint }) {
  const { pad, fMin, fMax, dbMin, dbMax } = GRAPH
  const fx = Math.log10(point.hz / fMin) / Math.log10(fMax / fMin)
  const fy = (dbMax - Math.min(dbMax, Math.max(dbMin, point.db))) / (dbMax - dbMin)
  const left = `calc(${pad.left}px + ${fx} * (100% - ${pad.left + pad.right}px))`
  const top = `calc(${pad.top}px + ${fy} * (100% - ${pad.top + pad.bottom}px))`
  return (
    <div className="pointer-events-none absolute inset-0" data-testid="curve-marker">
      <span
        className="absolute w-px bg-[var(--accent)] opacity-40"
        style={{ left, top: pad.top, bottom: pad.bottom }}
      />
      <span
        className="absolute h-3.5 w-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-[2.5px] border-white bg-[var(--accent)] shadow-[0_0_12px_var(--nf-glow),0_1px_2px_rgba(0,0,0,0.3)]"
        style={{ left, top }}
      />
      <span
        className={cn(
          'absolute flex items-baseline gap-2 whitespace-nowrap rounded-[12px] border border-[var(--nf-glass-rim)] bg-[var(--nf-color-surface-overlay)] px-3 py-[7px] shadow-[inset_0_1px_0_var(--nf-glass-spec),var(--nf-shadow-card)] backdrop-blur-[20px]',
          // Keep the pill inside the plot: flip left near 20 kHz, up near −18 dB.
          fx > 0.62 ? '-translate-x-[calc(100%+16px)]' : 'translate-x-4',
          fy > 0.62 ? '-translate-y-[calc(100%+12px)]' : 'translate-y-3',
        )}
        style={{ left, top }}
      >
        <span className="text-[12.5px] font-semibold tabular-nums">
          {formatFrequency(point.hz)}
        </span>
        <span className="text-[12.5px] font-semibold tabular-nums text-[var(--accent-focus)]">
          {signed(point.db)} dB
        </span>
        <span className="text-[12px] text-[var(--nf-color-text-secondary)]">
          {point.db < 0 ? 'largest cut' : 'largest boost'}
        </span>
      </span>
    </div>
  )
}
