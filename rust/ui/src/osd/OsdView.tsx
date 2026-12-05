import { Volume, Volume1, Volume2, VolumeX } from 'lucide-react'
import { useEffect, useState } from 'react'
import {
  getVolume,
  subscribeVolumeChanges,
  volumePathLabel,
  type VolumeChange,
} from '@/lib/volumeApi'

/** Bar fill for a 0–1 level; a muted output shows an empty bar. */
export function barFill(level: number, muted: boolean): number {
  if (muted || !Number.isFinite(level)) return 0
  return Math.max(0, Math.min(1, level))
}

function SpeakerIcon({ level, muted }: { level: number; muted: boolean }) {
  const props = { size: 20, strokeWidth: 2, 'aria-hidden': true } as const
  if (muted || level <= 0) return <VolumeX {...props} />
  if (level < 0.34) return <Volume {...props} />
  if (level < 0.67) return <Volume1 {...props} />
  return <Volume2 {...props} />
}

/**
 * The volume OSD: a compact pill rendered in its own transparent window
 * (`index.html?view=osd`). The backend shows and hides the window; this view
 * only follows `volume://changed`.
 */
export function OsdView({ initial = null }: { initial?: VolumeChange | null }) {
  const [volume, setVolume] = useState<VolumeChange | null>(initial)

  useEffect(() => {
    let off: (() => void) | undefined
    let cancelled = false
    void subscribeVolumeChanges(setVolume).then((unlisten) => {
      if (cancelled) unlisten()
      else off = unlisten
    })
    void getVolume()
      .then((current) => {
        if (!cancelled && current) setVolume((previous) => previous ?? current)
      })
      .catch(() => {})
    return () => {
      cancelled = true
      off?.()
    }
  }, [])

  if (!volume) return null
  const fill = barFill(volume.level, volume.muted)
  const percent = Math.round(Math.max(0, Math.min(1, volume.level)) * 100)

  // Layout follows 28-liquid-glass.mjs: speaker disc, name over a continuous
  // bar, path label over the level. The bar scales on the compositor so 1 %
  // steps animate without layout.
  return (
    <div className="flex h-screen w-screen items-center justify-center p-1">
      <div
        role="status"
        aria-label={volume.muted ? 'Volume muted' : `Volume ${percent} percent`}
        data-testid="osd"
        className="flex h-full w-full items-center gap-3 rounded-full border border-[var(--nf-color-border-subtle)] bg-[var(--nf-hud-bg)] pl-2 pr-4 text-[var(--nf-hud-fg)]"
      >
        <span
          className={
            volume.muted
              ? 'nf-control flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-[var(--nf-color-feedback-danger-surface)] text-[var(--nf-color-feedback-danger)]'
              : 'nf-control flex h-9 w-9 shrink-0 items-center justify-center rounded-full'
          }
        >
          <SpeakerIcon level={volume.level} muted={volume.muted} />
        </span>
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          <span
            className="truncate text-[11px] font-medium leading-[14px]"
            data-testid="osd-device"
          >
            {volume.deviceName ?? 'Output'}
          </span>
          <div
            className="h-[4px] overflow-hidden rounded-full bg-[var(--nf-color-border-default)]"
            aria-hidden="true"
          >
            <span
              data-testid="osd-fill"
              className="block h-full w-full origin-left rounded-full bg-[var(--nf-hud-bar)] transition-transform duration-100 ease-out motion-reduce:transition-none"
              style={{ transform: `scaleX(${fill})` }}
            />
          </div>
        </div>
        <div className="flex shrink-0 flex-col items-end gap-0.5">
          <span
            className="text-[10px] font-medium uppercase leading-3 tracking-wide text-[var(--nf-color-text-secondary)]"
            data-testid="osd-path"
          >
            {volumePathLabel(volume.path)}
          </span>
          <span
            className={
              volume.muted
                ? 'text-[11px] font-semibold leading-4 text-[var(--nf-color-feedback-danger)]'
                : 'font-mono text-[14px] font-semibold leading-4 tabular-nums'
            }
            data-testid="osd-percent"
          >
            {volume.muted ? 'Muted' : percent}
          </span>
        </div>
      </div>
    </div>
  )
}
