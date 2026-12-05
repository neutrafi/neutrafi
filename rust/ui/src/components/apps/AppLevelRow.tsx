import { MoreHorizontal, ShieldOff, Trash2, Volume2, VolumeX } from 'lucide-react'
import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties } from 'react'
import { StatusBadge, type StatusTone } from '@/components/StatusBadge'
import { Button } from '@/components/ui/button'
import type { AppLevel } from '@/lib/appsApi'
import { cn } from '@/lib/utils'
import { VolumeThrottle } from '@/lib/volumeThrottle'

const STATUS: Record<AppLevel['status'], { label: string; tone: StatusTone }> = {
  active: { label: 'Active', tone: 'live' },
  waiting: { label: 'Waiting', tone: 'bypassed' },
  excluded: { label: 'Excluded', tone: 'bypassed' },
  'no-tap': { label: 'No tap', tone: 'danger' },
}

interface AppLevelRowProps {
  app: AppLevel
  disabled: boolean
  disabledReason?: string | null
  supportsExclusions: boolean
  /** Hide the activity meter when the tap cannot report per-app peaks. */
  showActivity?: boolean
  /** Resolves once the level is applied, so the slider can drop its draft. */
  onLevelChange: (level: number) => void | Promise<void>
  onMutedChange: (muted: boolean) => void
  onRemove: () => void
  onOpenExclusions: () => void
}

export function AppLevelRow({
  app,
  disabled,
  disabledReason,
  supportsExclusions,
  showActivity = true,
  onLevelChange,
  onMutedChange,
  onRemove,
  onOpenExclusions,
}: AppLevelRowProps) {
  const [menuOpen, setMenuOpen] = useState(false)
  const menuId = useId()
  const menuRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const excluded = app.status === 'excluded'
  const status = STATUS[app.status]
  const effectiveDisabled = disabled || excluded

  // While dragging, show the thumb where the pointer is and send at most one
  // level per 50 ms; replies that arrive mid-drag cannot pull it back.
  const [draft, setDraft] = useState<number | null>(null)
  const changeRef = useRef(onLevelChange)
  useLayoutEffect(() => {
    changeRef.current = onLevelChange
  })
  const throttleRef = useRef<VolumeThrottle | null>(null)
  const throttle = () =>
    (throttleRef.current ??= new VolumeThrottle({
      intervalMs: 50,
      commit: (level) => changeRef.current(level),
    }))
  useEffect(() => () => throttleRef.current?.cancel(), [])
  const level = draft ?? app.level
  const settle = () => {
    if (draft === null) return
    void throttle()
      .flush()
      .finally(() => setDraft(null))
  }

  useEffect(() => {
    if (!menuOpen) return
    const onPointerDown = (event: PointerEvent) => {
      if (!menuRef.current?.contains(event.target as Node)) setMenuOpen(false)
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setMenuOpen(false)
        triggerRef.current?.focus()
      }
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [menuOpen])

  return (
    <li
      className={cn(
        'relative grid grid-cols-[minmax(0,1fr)_auto] gap-x-4 gap-y-2 px-3 py-3 lg:grid-cols-[minmax(220px,1.1fr)_140px_minmax(240px,1fr)_auto] lg:items-center',
        excluded && 'opacity-75',
      )}
      data-testid={`app-row-${app.identifier}`}
    >
      <div className="flex min-w-0 items-center gap-2.5">
        <span
          className="flex h-7 w-7 shrink-0 items-center justify-center rounded-field border border-[var(--nf-color-border-default)] text-[11px] font-semibold text-white"
          style={{ background: app.color }}
          aria-hidden="true"
        >
          {app.initial}
        </span>
        <div className="min-w-0">
          <div className="flex min-w-0 items-center gap-2">
            <span className="truncate text-[12px] font-medium">{app.name}</span>
            {app.muted && !excluded && (
              <span className="shrink-0 font-mono text-[10px] text-[var(--nf-color-feedback-warning)]">
                Muted
              </span>
            )}
          </div>
          <p className="truncate font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
            {app.identifier}
          </p>
        </div>
      </div>

      <div className="col-span-2 flex items-center gap-2 lg:col-span-1">
        <StatusBadge label={status.label} tone={status.tone} />
        {showActivity && (
          <div className="flex min-w-0 flex-1 items-center gap-1.5">
            <div
              className="nf-meter-track h-1.5 min-w-10 flex-1"
              role="meter"
              aria-label={`${app.name} activity`}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={app.status === 'waiting' ? 0 : app.activity}
              aria-valuetext={
                app.status === 'waiting' ? 'Waiting for audio' : `${app.activity} percent activity`
              }
            >
              <span
                className="absolute bottom-px left-px top-px rounded-[2px] bg-[var(--accent)]"
                style={{ width: `calc(${app.status === 'waiting' ? 0 : app.activity}% - 2px)` }}
              />
            </div>
          </div>
        )}
      </div>

      {excluded ? (
        <p className="col-span-2 flex items-center gap-1.5 font-mono text-[10px] text-[var(--nf-color-text-tertiary)] lg:col-span-1">
          <ShieldOff className="h-3 w-3" aria-hidden="true" />
          Bypassed · direct path, no gain or DSP
        </p>
      ) : (
        <div className="col-span-2 flex min-w-0 items-center gap-2 lg:col-span-1">
          <label className="sr-only" htmlFor={`level-${app.id}`}>
            {app.name} level
          </label>
          <input
            id={`level-${app.id}`}
            type="range"
            className="nf-range min-w-24 flex-1"
            min={0}
            max={100}
            step={1}
            value={level}
            disabled={effectiveDisabled}
            aria-label={`${app.name} level`}
            aria-valuetext={`${level} percent, attenuation only${app.muted ? ', muted' : ''}`}
            style={{ '--range-progress': `${level}%` } as CSSProperties}
            onChange={(event) => {
              const next = Number(event.target.value)
              setDraft(next)
              throttle().push(next)
            }}
            onPointerUp={settle}
            onKeyUp={settle}
            onBlur={settle}
          />
          <span className="w-9 text-right font-mono text-[10px] tabular-nums">{level}%</span>
        </div>
      )}

      <div className="col-start-2 row-start-1 flex items-center justify-end gap-1 lg:col-start-auto lg:row-start-auto">
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label={app.muted ? `Unmute ${app.name}` : `Mute ${app.name}`}
          aria-pressed={app.muted}
          disabled={effectiveDisabled}
          onClick={() => onMutedChange(!app.muted)}
        >
          {app.muted ? (
            <VolumeX className="h-4 w-4" aria-hidden="true" />
          ) : (
            <Volume2 className="h-4 w-4" aria-hidden="true" />
          )}
        </Button>
        <Button
          ref={triggerRef}
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label={`More actions for ${app.name}`}
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          aria-controls={menuOpen ? menuId : undefined}
          onClick={() => setMenuOpen((open) => !open)}
        >
          <MoreHorizontal className="h-4 w-4" aria-hidden="true" />
        </Button>
        {menuOpen && (
          <div
            ref={menuRef}
            id={menuId}
            role="menu"
            aria-label={`Actions for ${app.name}`}
            className="absolute right-2 top-11 z-20 w-56 rounded-panel border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-overlay)] p-1 shadow-overlay"
          >
            <button
              type="button"
              role="menuitem"
              className="flex w-full items-center gap-2 rounded-chip px-2 py-1.5 text-left text-[11px] hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
              onClick={() => {
                setMenuOpen(false)
                onOpenExclusions()
              }}
            >
              <ShieldOff className="h-3.5 w-3.5" aria-hidden="true" />
              {supportsExclusions ? 'Open exclusions' : 'Why exclusions differ'}
            </button>
            <button
              type="button"
              role="menuitem"
              className="flex w-full items-center gap-2 rounded-chip px-2 py-1.5 text-left text-[11px] text-[var(--nf-color-feedback-danger)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
              onClick={() => {
                setMenuOpen(false)
                onRemove()
              }}
            >
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              Remove app level
            </button>
          </div>
        )}
      </div>

      {disabledReason && (
        <p className="col-span-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)] lg:col-span-4">
          {disabledReason}
        </p>
      )}
    </li>
  )
}
