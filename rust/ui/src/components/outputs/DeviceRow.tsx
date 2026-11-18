import { Laptop, Mic, Monitor, Speaker, Usb } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { StatusBadge } from '@/components/StatusBadge'
import type { AudioDevice } from '@/lib/outputsApi'
import {
  hardwareVolumeLabel,
  sampleRateNote,
  supportsSampleRateChange,
  type Platform,
} from '@/lib/platform'
import { cn } from '@/lib/utils'

const TRANSPORTS: Record<AudioDevice['transport'], string> = {
  usb: 'USB',
  builtin: 'Built-in',
  hdmi: 'HDMI',
  virtual: 'Virtual',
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
  onSharedVolume,
}: {
  device: AudioDevice
  selected: boolean
  platform: Platform
  surveyActive: boolean
  profiles: ReadonlyArray<{ id: string; name: string }>
  onUse: () => void
  onProfileChange: (profileId: string | null) => void
  onSampleRate: () => void
  onSharedVolume: () => void
}) {
  const input = device.kind === 'input'
  const rateUnsupported = !supportsSampleRateChange(platform)
  const rateDisabled = rateUnsupported || surveyActive
  const rateLabel = rateUnsupported
    ? sampleRateNote(platform)
    : surveyActive
      ? 'Exit the survey first.'
      : 'Change sample rate'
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
            {selected && <StatusBadge label="Used" tone="live" />}
            {!device.connected && <StatusBadge label="Disconnected" tone="danger" />}
            {input && <StatusBadge label="Input" tone="bypassed" />}
          </div>
          <p className="mt-0.5 font-mono text-[9px] leading-4 text-[var(--nf-color-text-secondary)]">
            {TRANSPORTS[device.transport]} · {input ? 'input' : 'output'} ·{' '}
            {device.connected
              ? `${(device.sampleRate / 1000).toFixed(1)} kHz read-only`
              : 'not connected'}
            {' · '}
            {hardwareVolumeLabel(device.volume)}
          </p>
          {!input && (
            <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-2">
              <label className="flex items-center gap-1.5 text-[9px] text-[var(--nf-color-text-tertiary)]">
                <span className="nf-eyebrow">Default profile</span>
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
                  <span className="font-mono text-[8px] text-[var(--nf-color-text-tertiary)]">
                    {rateLabel}
                  </span>
                )}
              </div>
              {selected && device.volume === 'hardware' && (
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={onSharedVolume}
                  aria-label={`Set shared volume for ${device.name}`}
                >
                  Set shared volume
                </Button>
              )}
            </div>
          )}
          {input && (
            <p className="mt-1 font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
              Input only. Choose an output to hear the processed mix.
            </p>
          )}
        </div>
      </div>

      <div className="flex items-center justify-end gap-2 sm:pl-2">
        <span className="hidden font-mono text-[9px] text-[var(--nf-color-text-tertiary)] sm:inline">
          {device.volume === 'hardware' ? 'Hardware volume' : 'Software only'}
        </span>
        {input ? (
          <span className="font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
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
