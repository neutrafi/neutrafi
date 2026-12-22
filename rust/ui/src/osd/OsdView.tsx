import { useEffect, useState } from 'react'
import {
  getVolume,
  subscribeOsdFade,
  subscribeOsdNotice,
  subscribeVolumeChanges,
  volumePathLabel,
  type VolumeChange,
} from '@/lib/volumeApi'

/** Bar fill for a 0–1 level; a muted output shows an empty bar. */
export function barFill(level: number, muted: boolean): number {
  if (muted || !Number.isFinite(level)) return 0
  return Math.max(0, Math.min(1, level))
}

/** Speaker waves for a 0–1 level: none at 0, then one to three (the arcs of design icon volume-3). */
export function speakerWaves(level: number): number {
  if (!(level > 0)) return 0
  if (level < 0.34) return 1
  if (level < 0.67) return 2
  return 3
}

// Geometry from the volume-3 and mute icons. The filled style
// is reproduced directly: the cone is solid with its 1.75 outline, waves and
// the cross are 2 px round lines.
const CONE =
  'M3.5 10 a1 1 0 0 1 1-1 H7 l4.1-3.5 a.9.9 0 0 1 1.4.7 v11.6 a.9.9 0 0 1-1.4.7 L7 15 H4.5 a1 1 0 0 1-1-1 Z'
const WAVES = [
  'M14.5 10 a2.8 2.8 0 0 1 0 4',
  'M16.6 7.75 a6 6 0 0 1 0 8.5',
  'M18.7 5.75 a8.8 8.8 0 0 1 0 12.5',
]

/**
 * The design's volume and mute glyphs, 20 px, cropped to the
 * 20-unit live area as the design renders them.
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
      <path d={CONE} fill="currentColor" strokeWidth={1.75} />
      {muted ? (
        <path d="M16 9.75 L20.5 14.25 M20.5 9.75 L16 14.25" />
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
  const [notice, setNotice] = useState<string | null>(null)
  const [fading, setFading] = useState(false)

  useEffect(() => {
    let off: (() => void) | undefined
    let offFade: (() => void) | undefined
    let offNotice: (() => void) | undefined
    let cancelled = false
    void subscribeVolumeChanges((next) => {
      setFading(false)
      setNotice(null)
      setVolume(next)
    }).then((unlisten) => {
      if (cancelled) unlisten()
      else off = unlisten
    })
    void subscribeOsdFade(() => setFading(true)).then((unlisten) => {
      if (cancelled) unlisten()
      else offFade = unlisten
    })
    void subscribeOsdNotice((message) => {
      setFading(false)
      setNotice(message)
    }).then((unlisten) => {
      if (cancelled) unlisten()
      else offNotice = unlisten
    })
    void getVolume()
      .then((current) => {
        if (!cancelled && current) setVolume((previous) => previous ?? current)
      })
      .catch(() => {})
    return () => {
      cancelled = true
      off?.()
      offFade?.()
      offNotice?.()
    }
  }, [])

  const pill = `nf-glass flex h-screen w-screen rounded-full text-foreground transition-opacity duration-200 ease-out motion-reduce:transition-none ${fading ? 'opacity-0 motion-reduce:opacity-100' : ''}`
  if (notice !== null) {
    return (
      <div
        role="status"
        aria-label={notice}
        data-testid="osd-notice"
        className={`${pill} items-center px-[17px]`}
      >
        <span className="line-clamp-4 text-[11px] font-semibold leading-[13px]">{notice}</span>
      </div>
    )
  }
  if (!volume) return null
  const fill = barFill(volume.level, volume.muted)
  const percent = Math.round(Math.max(0, Math.min(1, volume.level)) * 100)

  // Layout in the 240×64 capsule (the native material has the same 32 px
  // radius): a lit 40 px speaker well on the left, then two rows that take the
  // rest of the width. The top row is the device name alone, on two lines when
  // it is long: the window ignores the pointer, so a tooltip cannot show the
  // rest. The bottom row is the level bar, the path tag and the percent on one
  // baseline. The two rows are centred vertically. Offsets allow for the 1 px
  // glass rim.
  const name = volume.deviceName ?? 'Output'
  return (
    <div
      role="status"
      aria-label={volume.muted ? 'Volume muted' : `Volume ${percent} percent`}
      data-testid="osd"
      className={`${pill} items-start gap-3 pl-[11px] pr-[17px]`}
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
      <div className="flex min-w-0 flex-1 flex-col justify-center self-stretch">
        <span
          className="line-clamp-2 text-[12px] font-semibold leading-[15px]"
          data-testid="osd-device"
        >
          {name}
        </span>
        <div className="mt-1.5 flex items-baseline gap-2">
          <div
            className="nf-meter-track nf-osd-track h-1.5 min-w-0 flex-1 self-center"
            aria-hidden="true"
          >
            {fill > 0 && (
              <span
                data-testid="osd-fill"
                className="nf-meter-fill min-w-1.5 transition-[width] duration-100 ease-out motion-reduce:transition-none"
                style={{ width: `${fill * 100}%` }}
              />
            )}
          </div>
          <span
            className="shrink-0 text-[10.5px] font-semibold leading-[13px] text-[var(--nf-color-text-tertiary)]"
            data-testid="osd-path"
          >
            {volumePathLabel(volume.path)}
          </span>
          <span
            className={
              volume.muted
                ? 'shrink-0 min-w-[3ch] text-right text-[12px] font-semibold leading-[18px] text-[var(--nf-osd-danger)]'
                : 'shrink-0 min-w-[3ch] text-right text-[15px] font-semibold leading-[18px] tabular-nums'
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
