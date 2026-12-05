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

/** Speaker waves for a 0–1 level: none at 0, then one to three (design icons volume-0…3). */
export function speakerWaves(level: number): number {
  if (!(level > 0)) return 0
  if (level < 0.34) return 1
  if (level < 0.67) return 2
  return 3
}

const WAVES = [
  'M13.5 9.5 C15 10.7 15 13.3 13.5 14.5',
  'M16 7.5 C18.5 9.3 18.5 14.7 16 16.5',
  'M18.5 5.5 C22 8.5 22 15.5 18.5 18.5',
]

/**
 * The design's volume and mute glyphs (design/icons/svg), 20 px with a 2 px
 * stroke, cropped to the 20-unit live area as the design renders them.
 */
function SpeakerIcon({ level, muted }: { level: number; muted: boolean }) {
  const waves = speakerWaves(level)
  return (
    <svg
      width={20}
      height={20}
      viewBox="2 2 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      data-testid="osd-icon"
      data-waves={muted ? 'muted' : waves}
    >
      <path d="M3 9.5 H6.5 L11 5.5 V18.5 L6.5 14.5 H3 Z" />
      {muted ? (
        <path d="M14 9.5 L19 14.5 M19 9.5 L14 14.5" />
      ) : (
        WAVES.slice(0, waves).map((d) => <path key={d} d={d} />)
      )}
    </svg>
  )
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

  // drawOsd in 28-liquid-glass.mjs: the capsule fills the 240×64 window (the
  // native material has the same 32 px radius); a lit 40 px speaker well, the
  // name over a 6 px glowing level bar, the path over the level. Offsets
  // allow for the 1 px glass rim.
  return (
    <div
      role="status"
      aria-label={volume.muted ? 'Volume muted' : `Volume ${percent} percent`}
      data-testid="osd"
      className="nf-glass flex h-screen w-screen items-start gap-3 rounded-full pl-[11px] pr-[17px] text-foreground"
    >
      <span
        className={
          volume.muted
            ? 'nf-osd-well-muted mt-[11px] flex h-10 w-10 shrink-0 items-center justify-center rounded-full'
            : 'nf-accent-fill mt-[11px] flex h-10 w-10 shrink-0 items-center justify-center rounded-full'
        }
      >
        <SpeakerIcon level={volume.level} muted={volume.muted} />
      </span>
      <div className="flex w-[112px] shrink-0 flex-col pt-[13px]">
        <span
          className="truncate text-[12px] font-semibold leading-[15px]"
          data-testid="osd-device"
        >
          {volume.deviceName ?? 'Output'}
        </span>
        <div className="nf-meter-track nf-osd-track mt-[9px] h-1.5" aria-hidden="true">
          {fill > 0 && (
            <span
              data-testid="osd-fill"
              className="nf-meter-fill min-w-1.5 transition-[width] duration-100 ease-out motion-reduce:transition-none"
              style={{ width: `${fill * 100}%` }}
            />
          )}
        </div>
      </div>
      <div className="flex min-w-0 flex-1 flex-col items-end pt-[14px]">
        <span
          className="text-[10.5px] font-semibold leading-[13px] text-[var(--nf-color-text-tertiary)]"
          data-testid="osd-path"
        >
          {volumePathLabel(volume.path)}
        </span>
        <span
          className={
            volume.muted
              ? 'mt-1 text-[12px] font-semibold leading-[18px] text-[var(--nf-osd-danger)]'
              : 'mt-1 text-[15px] font-semibold leading-[18px] tabular-nums'
          }
          data-testid="osd-percent"
        >
          {volume.muted ? 'Muted' : percent}
        </span>
      </div>
    </div>
  )
}
