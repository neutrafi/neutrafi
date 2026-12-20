import { ChevronRight, Laptop, Mic, Monitor, Speaker, Usb, Volume2, VolumeX } from 'lucide-react'
import type { CSSProperties } from 'react'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import { StatusBadge } from '@/components/StatusBadge'
import type { AudioDevice, OutputsState } from '@/lib/outputsApi'
import {
  hardwareVolumeLabel,
  sampleRateNote,
  supportsSampleRateChange,
  type Platform,
} from '@/lib/platform'
import { VolumeThrottle } from '@/lib/volumeThrottle'
import { cn } from '@/lib/utils'
import { FormatDisclosure } from '@/pages/outputs/FormatControls'

const TRANSPORTS: Record<AudioDevice['transport'], string> = {
  usb: 'USB',
  builtin: 'Built-in',
  hdmi: 'HDMI',
  virtual: 'Virtual',
  bluetooth: 'Bluetooth',
  aggregate: 'Aggregate',
  displayPort: 'DisplayPort',
  airPlay: 'AirPlay',
  thunderbolt: 'Thunderbolt',
  firewire: 'FireWire',
  pci: 'PCI',
  unknown: 'Unknown',
}

function DeviceIcon({ device }: { device: AudioDevice }) {
  const Icon =
    device.kind === 'input'
      ? Mic
      : device.transport === 'builtin'
        ? Laptop
        : device.transport === 'hdmi'
          ? Monitor
          : device.transport === 'usb'
            ? Usb
            : Speaker
  return <Icon className="h-4 w-4" aria-hidden="true" />
}

export function DeviceRow({
  device,
  selected,
  platform,
  surveyActive,
  profiles,
  onUse,
  onProfileChange,
  onSampleRate,
  onVolumeInput,
  onVolumeSettled,
  onMuteChange,
  onState,
  onNotice,
}: {
  device: AudioDevice
  selected: boolean
  platform: Platform
  surveyActive: boolean
  profiles: ReadonlyArray<{ id: string; name: string }>
  onUse: () => void
  onProfileChange: (profileId: string | null) => void
  onSampleRate: () => void
  /** Throttled during a drag; the parent should not replace its state here. */
  onVolumeInput: (percent: number) => void
  /** Called once after release, for a single state refresh. */
  onVolumeSettled: () => void
  onMuteChange: (muted: boolean) => void
  /** Format changes (sample rate) return the whole outputs state. */
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
}) {
  const input = device.kind === 'input'
  const rateUnsupported =
    !supportsSampleRateChange(platform) || device.capabilities?.sampleRate === false
  const rateDisabled = rateUnsupported || surveyActive
  const rateLabel =
    device.sampleRateReason ??
    (device.capabilities?.sampleRate === false
      ? 'The device reports its sample rate read-only.'
      : rateUnsupported
        ? sampleRateNote(platform)
        : surveyActive
          ? 'Finish or exit the measurement first.'
          : 'Change sample rate')
  const volumeUnsupported =
    input || device.volume === 'none' || device.capabilities?.volume === false
  const volumeWritable =
    !volumeUnsupported && (device.volumeWritable ?? device.volume === 'hardware')
  const volumePercent = Math.round(
    Math.max(0, Math.min(1, device.volumeLevel ?? (device.volume === 'hardware' ? 0.68 : 1))) * 100,
  )
  const inputRef = useRef(onVolumeInput)
  useLayoutEffect(() => {
    inputRef.current = onVolumeInput
  }, [onVolumeInput])
  // Created on first use from an event handler, so render never touches refs.
  const throttleRef = useRef<VolumeThrottle | null>(null)
  const throttle = () =>
    (throttleRef.current ??= new VolumeThrottle({
      intervalMs: 30,
      commit: (value) => inputRef.current(value),
    }))
  const [draft, setDraft] = useState<number | null>(null)
  const [releaseTick, setReleaseTick] = useState(0)
  const draggingRef = useRef(false)
  const shownPercent = draft ?? volumePercent

  useEffect(() => () => throttleRef.current?.cancel(), [])

  // Keep the optimistic value while dragging (and until the device listener
  // reports it back) so a stale `device://changed` refresh cannot drag the
  // thumb backwards under the user's finger.
  useEffect(() => {
    if (draggingRef.current || draft === null) return
    // Clear right away once the device echoes the value back, otherwise
    // after 800 ms. Always deferred, so the effect never sets state
    // synchronously.
    const settled = Math.abs(volumePercent - draft) <= 1
    const timer = window.setTimeout(
      () => {
        if (!draggingRef.current) setDraft(null)
      },
      settled ? 0 : 800,
    )
    return () => window.clearTimeout(timer)
  }, [volumePercent, draft, releaseTick])

  const beginDrag = () => {
    draggingRef.current = true
  }
  const settleDrag = () => {
    if (!draggingRef.current) return
    draggingRef.current = false
    void throttle().flush()
    setReleaseTick((value) => value + 1)
    onVolumeSettled()
  }

  const muteWritable = !input && device.muteWritable === true && (device.capabilities?.mute ?? true)
  const volumeReason = input
    ? 'This is an input; its level is not a playback control.'
    : device.volume === 'none'
      ? 'This device reports no hardware volume control. Neutrafi software volume is used.'
      : device.capabilities?.volume === false
        ? 'The device exposes a level, but it is read-only.'
        : 'The driver or another app owns this level.'
  return (
    <li
      className={cn(
        'grid gap-3 px-5 py-3.5 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-start',
        selected && 'bg-[var(--nf-ink-tint)]',
        !device.connected && 'opacity-65',
      )}
      data-testid={`device-row-${device.id}`}
    >
      <div className="flex min-w-0 items-start gap-3">
        <span
          className={cn(
            'flex h-9 w-9 shrink-0 items-center justify-center rounded-full',
            selected ? 'nf-accent-fill' : 'nf-control text-[var(--nf-color-text-secondary)]',
          )}
        >
          <DeviceIcon device={device} />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex min-h-5 flex-wrap items-center gap-2">
            <span className="truncate text-[14px] font-semibold leading-5">{device.name}</span>
            {!device.connected && <StatusBadge label="Disconnected" tone="danger" />}
            {input && <StatusBadge label="Input" tone="bypassed" />}
          </div>
          <p className="mt-0.5 text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]">
            {TRANSPORTS[device.transport]} · {input ? 'input' : 'output'} ·{' '}
            {device.connected ? `${(device.sampleRate / 1000).toFixed(1)} kHz` : 'not connected'}
            {' · '}
            {hardwareVolumeLabel(device.volume)}
          </p>
          {!input && (
            <details className="group mt-1.5" data-testid={`device-details-${device.id}`}>
              <summary className="inline-flex cursor-pointer select-none items-center gap-1 rounded-full text-[12px] font-medium text-[var(--nf-color-text-secondary)] hover:text-foreground [&::-webkit-details-marker]:hidden">
                <ChevronRight
                  className="h-3.5 w-3.5 transition-transform group-open:rotate-90"
                  aria-hidden="true"
                />
                Details
              </summary>
              <div className="nf-well mt-2.5 flex flex-wrap items-center gap-x-5 gap-y-3 p-3.5">
                <label className="flex items-center gap-2 text-[12px] text-[var(--nf-color-text-secondary)]">
                  <span>Default profile</span>
                  <select
                    className="nf-select"
                    aria-label={`Default profile for ${device.name}`}
                    value={device.defaultProfileId ?? ''}
                    disabled={!device.connected}
                    onChange={(event) => onProfileChange(event.target.value || null)}
                  >
                    <option value="">No profile (Flat)</option>
                    {profiles.map((profile) => (
                      <option key={profile.id} value={profile.id}>
                        {profile.name}
                      </option>
                    ))}
                  </select>
                </label>
                <div className="flex items-center gap-2">
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    aria-label={`Change sample rate for ${device.name} (currently ${(device.sampleRate / 1000).toFixed(1)} kHz)`}
                    disabled={rateDisabled || !device.connected}
                    title={rateLabel}
                    onClick={onSampleRate}
                  >
                    Sample rate {(device.sampleRate / 1000).toFixed(1)} kHz
                  </Button>
                  {rateUnsupported && <span className="nf-meta">{rateLabel}</span>}
                </div>
                <div className="flex min-w-[260px] flex-1 items-center gap-3">
                  <label
                    className="text-[12px] text-[var(--nf-color-text-secondary)]"
                    htmlFor={`volume-${device.id}`}
                  >
                    Volume
                  </label>
                  <input
                    id={`volume-${device.id}`}
                    type="range"
                    className="nf-range min-w-20 flex-1"
                    min={0}
                    max={100}
                    step={1}
                    value={shownPercent}
                    disabled={!volumeWritable}
                    aria-label={`${device.name} volume`}
                    aria-valuetext={volumeWritable ? `${shownPercent} percent` : volumeReason}
                    title={volumeWritable ? 'Device hardware volume' : volumeReason}
                    style={{ '--range-progress': `${shownPercent}%` } as CSSProperties}
                    onPointerDown={beginDrag}
                    onPointerUp={settleDrag}
                    onPointerCancel={settleDrag}
                    onKeyDown={beginDrag}
                    onKeyUp={settleDrag}
                    onBlur={settleDrag}
                    onChange={(event) => {
                      const next = Number(event.target.value)
                      draggingRef.current = true
                      setDraft(next)
                      throttle().push(next)
                    }}
                  />
                  <span className="w-10 text-right text-[13px] font-semibold tabular-nums">
                    {shownPercent}%
                  </span>
                  <button
                    type="button"
                    className="nf-control flex h-8 w-8 shrink-0 items-center justify-center rounded-full text-[var(--nf-color-text-primary)] disabled:opacity-45"
                    aria-label={device.muted ? `Unmute ${device.name}` : `Mute ${device.name}`}
                    aria-pressed={device.muted === true}
                    disabled={!muteWritable}
                    title={muteWritable ? 'Device mute' : 'This device reports mute read-only.'}
                    onClick={() => onMuteChange(!(device.muted === true))}
                  >
                    {device.muted ? (
                      <VolumeX className="h-4 w-4" aria-hidden="true" />
                    ) : (
                      <Volume2 className="h-4 w-4" aria-hidden="true" />
                    )}
                  </button>
                  {!muteWritable && (
                    <span className="nf-meta">Mute is read-only on this device.</span>
                  )}
                </div>
                {!volumeWritable && <span className="nf-meta w-full">{volumeReason}</span>}
              </div>
            </details>
          )}
          {!input && !selected && (
            <FormatDisclosure
              device={device}
              platform={platform}
              surveyActive={surveyActive}
              onState={onState}
              onNotice={onNotice}
            />
          )}
          {input && (
            <p className="nf-meta mt-1">Input only. Choose an output to hear the corrected mix.</p>
          )}
        </div>
      </div>

      <div className="flex items-center justify-end gap-2 sm:min-h-9 sm:pl-2">
        {input ? (
          <span className="nf-meta">Not a playback target</span>
        ) : selected ? (
          <span
            className="nf-badge"
            data-tone="live"
            title={`${device.name} is the current output`}
          >
            <span className="nf-badge-dot" aria-hidden="true" />
            In use
          </span>
        ) : (
          <Button
            type="button"
            variant="secondary"
            size="sm"
            disabled={!device.connected}
            onClick={onUse}
          >
            Use this output
          </Button>
        )}
      </div>
    </li>
  )
}
