import { Pause, Play, Trash2, TriangleAlert, Volume2, VolumeX } from 'lucide-react'
import type { ReactNode } from 'react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { NumberInput } from '@/components/ui/number-input'
import { StatusBadge } from '@/components/StatusBadge'
import type { OutputGroup, OutputRoute } from '@/lib/outputsApi'

export function GroupCard({
  group,
  sound,
  routes,
  disabled,
  playbackDisabled = false,
  playbackReason,
  onTogglePlaying,
  onDestinationMuted,
  onDestinationTrim,
  onDelete,
}: {
  group: OutputGroup
  /** The correction, target and EQ of this group. */
  sound?: ReactNode
  routes: OutputRoute[]
  disabled: boolean
  playbackDisabled?: boolean
  playbackReason?: string
  onTogglePlaying: () => void
  onDestinationMuted: (routeId: string, muted: boolean) => void
  onDestinationTrim: (routeId: string, trimDb: number) => void
  onDelete: () => void
}) {
  const blocked = Boolean(group.error)
  return (
    <article
      className="nf-card overflow-hidden"
      aria-labelledby={`group-${group.id}-title`}
      data-testid={`group-${group.id}`}
    >
      <div className="flex flex-wrap items-start justify-between gap-2 px-5 pb-3 pt-4">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <h3 id={`group-${group.id}-title`} className="text-[15px] font-semibold">
              {group.name}
            </h3>
            <StatusBadge
              label={blocked ? 'Blocked' : group.playing ? 'Playing' : 'Stopped'}
              tone={blocked ? 'danger' : group.playing ? 'live' : 'bypassed'}
            />
          </div>
          <p className="nf-meta mt-0.5">
            {group.destinations.length} destinations · {(group.sampleRate / 1000).toFixed(1)} kHz ·{' '}
            {blocked ? 'clock mismatch' : 'level matched'}
          </p>
          {sound}
        </div>
        <div className="flex items-center gap-1">
          <Button
            type="button"
            variant="secondary"
            size="sm"
            disabled={disabled || blocked || playbackDisabled}
            aria-label={`${group.playing ? 'Pause' : 'Play'} ${group.name}`}
            title={playbackDisabled ? playbackReason : undefined}
            onClick={onTogglePlaying}
          >
            {group.playing ? (
              <Pause className="h-3.5 w-3.5" aria-hidden="true" />
            ) : (
              <Play className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            {group.playing ? 'Pause' : 'Play'}
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label={`Delete ${group.name} group`}
            disabled={disabled}
            onClick={onDelete}
          >
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
      </div>

      {group.error && (
        <div role="alert" className="nf-note mx-5 mb-3" data-tone="danger">
          <TriangleAlert aria-hidden="true" />
          Devices disagree on sample rate: {(group.error.rates[0] / 1000).toFixed(1)} kHz and{' '}
          {(group.error.rates[1] / 1000).toFixed(1)} kHz. Change it in Audio MIDI Setup, then
          rescan.
        </div>
      )}

      {group.notice && (
        <p role="status" className="nf-note mx-5 mb-3" data-tone="warning">
          <TriangleAlert aria-hidden="true" />
          {group.notice}
        </p>
      )}

      <ul className="divide-y divide-[var(--nf-ink-line)] border-t border-[var(--nf-ink-line)]">
        {group.destinations.map((destination) => {
          const route = routes.find((entry) => entry.id === destination.routeId)
          const checkboxId = `group-${group.id}-${destination.routeId}`
          const unavailable = !route || route.unavailable
          return (
            <li
              key={destination.routeId}
              className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 gap-y-1 px-5 py-2.5 sm:grid-cols-[minmax(0,1fr)_130px_130px_auto]"
            >
              <div className="flex items-center gap-2.5">
                <Checkbox
                  id={checkboxId}
                  checked={!destination.muted}
                  disabled={disabled || unavailable}
                  onCheckedChange={(value) =>
                    onDestinationMuted(destination.routeId, value !== true)
                  }
                />
                <label htmlFor={checkboxId} className="min-w-0 text-[13px] font-medium">
                  <span className="block truncate">{route?.name ?? 'Missing route'}</span>
                </label>
              </div>
              <p className="col-span-2 text-[12px] text-[var(--nf-color-text-tertiary)] sm:col-span-1">
                {unavailable
                  ? 'Unavailable'
                  : `Outputs ${route?.leftChannel}–${route?.rightChannel}`}
              </p>
              <label className="flex items-center gap-2 justify-self-end text-[12px] text-[var(--nf-color-text-secondary)]">
                <span className="sr-only">
                  Trim for {route?.name ?? 'destination'} in {group.name}
                </span>
                <NumberInput
                  className="w-20 px-2 text-right text-[12.5px] tabular-nums"
                  min={-24}
                  max={0}
                  step={0.1}
                  value={destination.trimDb}
                  disabled={disabled || unavailable}
                  aria-label={`Trim for ${route?.name ?? 'destination'} in ${group.name}`}
                  onCommit={(trimDb) => onDestinationTrim(destination.routeId, trimDb)}
                />
                dB
              </label>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label={`${destination.muted ? 'Unmute' : 'Mute'} ${route?.name ?? 'destination'} in ${group.name}`}
                aria-pressed={destination.muted}
                disabled={disabled || unavailable}
                onClick={() => onDestinationMuted(destination.routeId, !destination.muted)}
              >
                {destination.muted ? (
                  <VolumeX className="h-3.5 w-3.5" aria-hidden="true" />
                ) : (
                  <Volume2 className="h-3.5 w-3.5" aria-hidden="true" />
                )}
              </Button>
            </li>
          )
        })}
      </ul>

      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--nf-ink-line)] px-5 py-2.5">
        <Button type="button" variant="ghost" size="sm" disabled={disabled} onClick={onDelete}>
          Delete group
        </Button>
        <span className="nf-meta">Trims apply live · each destination keeps its own level</span>
      </div>
    </article>
  )
}
