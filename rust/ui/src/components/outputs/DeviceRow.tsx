import { Laptop, Mic, Monitor, Speaker, Usb, Volume2, VolumeX } from 'lucide-react'
import type { CSSProperties } from 'react'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import { StatusBadge } from '@/components/StatusBadge'
import type { AudioDevice } from '@/lib/outputsApi'
import {
  hardwareVolumeLabel,
  sampleRateNote,
  supportsSampleRateChange,
  type Platform,
} from '@/lib/platform'
import { VolumeThrottle } from '@/lib/volumeThrottle'
import { cn } from '@/lib/utils'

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
}) {
  const input = device.kind === 'input'
  const rateUnsupported =
    !supportsSampleRateChange(platform) || device.capabilities?.sampleRate === false
  const rateDisabled = rateUnsupported || surveyActive
  const rateLabel =
    device.capabilities?.sampleRate === false
      ? 'The device reports its sample rate read-only.'
      : rateUnsupported
        ? sampleRateNote(platform)
        : surveyActive
          ? 'Finish or exit the measurement first.'
          : 'Change sample rate'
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
    const timer = window.setTimeout(() => {
      if (!draggingRef.current) setDraft(null)
    }, settled ? 0 : 800)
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
        'grid gap-2 px-3 py-3 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center',
        selected && 'border-l-2 border-[var(--accent)]',
        !device.connected && 'opacity-65',
      )}
      data-testid={`device-row-${device.id}`}
    >
      <div className="flex min-w-0 items-start gap-2.5">
        <span
          className={cn(
            'mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-field border border-[var(--nf-color-border-default)]',
            selected
              ? 'bg-[var(--accent)] text-[var(--accent-fg)]'
              : 'bg-[var(--nf-color-surface-sunken)] text-[var(--nf-color-text-secondary)]',
          )}
        >
          <DeviceIcon device={device} />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <span className="truncate text-[12px] font-medium">{device.name}</span>
            {!device.connected && <StatusBadge label="Disconnected" tone="danger" />}
            {input && <StatusBadge label="Input" tone="bypassed" />}
          </div>
          <p className="mt-0.5 font-mono text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
            {TRANSPORTS[device.transport]} · {input ? 'input' : 'output'} ·{' '}
            {device.connected ? `${(device.sampleRate / 1000).toFixed(1)} kHz` : 'not connected'}
            {' · '}
            {hardwareVolumeLabel(device.volume)}
          </p>
          {!input && (
            <details className="group mt-1" data-testid={`device-details-${device.id}`}>
              <summary className="inline-flex cursor-pointer select-none items-center text-[11px] font-medium text-[var(--accent)] hover:underline">
                Details
              </summary>
              <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-2">
                <label className="flex items-center gap-1.5 text-[10px] text-[var(--nf-color-text-tertiary)]">
                  <span>Default profile</span>
                  <select
                    className="h-6 rounded-control border border-[var(--nf-color-border-strong)] bg-card px-1.5 text-[10px] text-foreground disabled:opacity-50"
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
                <div className="flex items-center gap-1.5">
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    aria-label={`Change sample rate for ${device.name} (currently ${(device.sampleRate / 1000).toFixed(1)} kHz)`}
                    disabled={rateDisabled || !device.connected}
                    title={rateLabel}
                    onClick={onSampleRate}
                  >
                    Sample rate {(device.sampleRate / 1000).toFixed(1)} kHz
                  </Button>
                  {rateUnsupported && (
                    <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                      {rateLabel}
                    </span>
                  )}
                </div>
                <div className="flex min-w-[240px] flex-1 items-center gap-2">
                  <label
                    className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]"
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
                  <span className="w-8 text-right font-mono text-[10px] tabular-nums">
                    {shownPercent}%
                  </span>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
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
                  </Button>
                  {!muteWritable && (
                    <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                      Mute is read-only on this device.
                    </span>
                  )}
                </div>
                {!volumeWritable && (
                  <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                    {volumeReason}
                  </span>
                )}
              </div>
            </details>
          )}
          {input && (
            <p className="mt-1 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              Input only. Choose an output to hear the corrected mix.
            </p>
          )}
        </div>
      </div>

      <div className="flex items-center justify-end gap-2 sm:pl-2">
        {input ? (
          <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            Not a playback target
          </span>
        ) : selected ? (
          <Button
            type="button"
            variant="secondary"
            size="sm"
            disabled
            aria-label={`${device.name} is the current output`}
          >
            Used
          </Button>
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
