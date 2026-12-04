import { Volume, Volume1, Volume2, VolumeX } from 'lucide-react'
import { useEffect, useState } from 'react'
import {
  getVolume,
  subscribeVolumeChanges,
  volumePathLabel,
  type VolumeChange,
} from '@/lib/volumeApi'

export const OSD_SEGMENTS = 16

/** Lit segments for a 0–1 level; a muted output lights none. */
export function litSegments(level: number, muted: boolean): number {
  if (muted) return 0
  return Math.round(Math.max(0, Math.min(1, level)) * OSD_SEGMENTS)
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
  const lit = litSegments(volume.level, volume.muted)
  const percent = Math.round(Math.max(0, Math.min(1, volume.level)) * 100)

  return (
    <div className="flex h-screen w-screen items-center justify-center p-1">
      <div
        role="status"
        aria-label={volume.muted ? 'Volume muted' : `Volume ${percent} percent`}
        data-testid="osd"
        className="flex h-full w-full items-center gap-3 rounded-full border border-[var(--nf-color-border-subtle)] bg-[var(--nf-hud-bg)] px-4 text-[var(--nf-hud-fg)]"
      >
        <SpeakerIcon level={volume.level} muted={volume.muted} />
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <div className="flex items-baseline justify-between gap-2 text-[11px] leading-[14px]">
            <span
              className="truncate text-[var(--nf-color-text-secondary)]"
              data-testid="osd-device"
            >
              {volume.deviceName ?? 'Output'}
            </span>
            <span
              className="shrink-0 font-medium text-[var(--nf-color-text-secondary)]"
              data-testid="osd-path"
            >
              {volumePathLabel(volume.path)}
            </span>
          </div>
          <div className="flex items-center gap-2">
            <div className="flex flex-1 gap-[2px]" aria-hidden="true">
              {Array.from({ length: OSD_SEGMENTS }, (_, index) => (
                <span
                  key={index}
                  data-lit={index < lit}
                  className={
                    index < lit
                      ? 'h-[6px] flex-1 rounded-[1px] bg-[var(--nf-hud-bar)]'
                      : 'h-[6px] flex-1 rounded-[1px] bg-[var(--nf-color-border-default)]'
                  }
                />
              ))}
            </div>
            <span
              className="w-[40px] shrink-0 text-right font-mono text-[12px] tabular-nums"
              data-testid="osd-percent"
            >
              {volume.muted ? 'Muted' : `${percent}%`}
            </span>
          </div>
        </div>
      </div>
    </div>
  )
}
