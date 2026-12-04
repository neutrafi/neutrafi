import { Pause, Play, Trash2, Volume2, VolumeX } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { StatusBadge } from '@/components/StatusBadge'
import type { OutputGroup, OutputRoute } from '@/lib/outputsApi'

export function GroupCard({
  group,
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
      <div className="flex flex-wrap items-start justify-between gap-2 p-3">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <h3 id={`group-${group.id}-title`} className="text-[14px] font-semibold">
              {group.name}
            </h3>
            <StatusBadge
              label={blocked ? 'Blocked' : group.playing ? 'Playing' : 'Stopped'}
              tone={blocked ? 'danger' : group.playing ? 'live' : 'bypassed'}
            />
          </div>
          <p className="mt-0.5 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {group.destinations.length} destinations · {(group.sampleRate / 1000).toFixed(1)} kHz ·{' '}
            {blocked ? 'clock mismatch' : 'level matched'}
          </p>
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
        <div
          role="alert"
          className="mx-3 mb-2 rounded-field bg-[var(--nf-color-feedback-danger-surface)] px-2.5 py-1.5 text-[10px] text-[var(--nf-color-feedback-danger)]"
        >
          Devices disagree on sample rate: {(group.error.rates[0] / 1000).toFixed(1)} kHz and{' '}
          {(group.error.rates[1] / 1000).toFixed(1)} kHz. Change it in Audio MIDI Setup, then
          rescan.
        </div>
      )}

      {group.notice && (
        <p
          role="status"
          className="mx-3 mb-2 rounded-field bg-[var(--nf-color-feedback-warning-surface)] px-2.5 py-1.5 text-[10px] text-[var(--nf-color-feedback-warning)]"
        >
          {group.notice}
        </p>
      )}

      <ul className="divide-y divide-[var(--nf-color-border-subtle)] border-t border-[var(--nf-color-border-subtle)]">
        {group.destinations.map((destination) => {
          const route = routes.find((entry) => entry.id === destination.routeId)
          const checkboxId = `group-${group.id}-${destination.routeId}`
          const unavailable = !route || route.unavailable
          return (
            <li
              key={destination.routeId}
              className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-3 py-2 sm:grid-cols-[minmax(0,1fr)_120px_120px_auto]"
            >
              <div className="flex items-center gap-2">
                <Checkbox
                  id={checkboxId}
                  checked={!destination.muted}
                  disabled={disabled || unavailable}
                  onCheckedChange={(value) =>
                    onDestinationMuted(destination.routeId, value !== true)
                  }
                />
                <label htmlFor={checkboxId} className="min-w-0 text-[11px] font-medium">
                  <span className="block truncate">{route?.name ?? 'Missing route'}</span>
                </label>
              </div>
              <p className="col-span-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)] sm:col-span-1">
                {unavailable
                  ? 'Unavailable'
                  : `Outputs ${route?.leftChannel}–${route?.rightChannel}`}
              </p>
              <label className="flex items-center gap-1.5 justify-self-end font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                <span className="sr-only">
                  Trim for {route?.name ?? 'destination'} in {group.name}
                </span>
                <input
                  type="number"
                  className="h-6 w-20 rounded-control border border-[var(--nf-color-border-strong)] bg-card px-1 text-right font-mono text-[10px] text-foreground disabled:opacity-50"
                  min={-24}
                  max={0}
                  step={0.1}
                  value={destination.trimDb}
                  disabled={disabled || unavailable}
                  aria-label={`Trim for ${route?.name ?? 'destination'} in ${group.name}`}
                  onChange={(event) =>
                    onDestinationTrim(destination.routeId, Number(event.target.value))
                  }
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

      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--nf-color-border-subtle)] px-3 py-2">
        <Button type="button" variant="ghost" size="xs" disabled={disabled} onClick={onDelete}>
          Delete group
        </Button>
        <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
          Trims apply live · each destination keeps its own level
        </span>
      </div>
    </article>
  )
}
