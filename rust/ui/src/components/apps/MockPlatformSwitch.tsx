import { isTauri } from '@/lib/api'
import { PLATFORMS, type Platform } from '@/lib/platform'

/**
 * Browser-only platform switch. It exists so the preview can demonstrate the
 * disabled-with-reason states without the desktop host; the query parameter is
 * the source of truth and switching reloads the mock with that platform.
 */
export function MockPlatformSwitch({ platform }: { platform: Platform }) {
  if (isTauri) return null
  const change = (next: Platform) => {
    if (next === platform) return
    const url = new URL(window.location.href)
    url.searchParams.set('platform', next)
    window.location.assign(url.toString())
  }
  return (
    <div className="mt-6 flex flex-wrap items-center gap-2 border-t border-[var(--nf-color-border-subtle)] pt-3">
      <span className="nf-eyebrow">Browser mock</span>
      <div className="nf-segmented" role="group" aria-label="Preview platform">
        {PLATFORMS.map((entry) => (
          <button
            key={entry.id}
            type="button"
            className="nf-segment"
            aria-pressed={entry.id === platform}
            onClick={() => change(entry.id)}
          >
            {entry.label}
          </button>
        ))}
      </div>
      <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
        ?platform={platform}
      </span>
    </div>
  )
}
