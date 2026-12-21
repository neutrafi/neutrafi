import {
  EyeOff,
  MoreHorizontal,
  Pin,
  PinOff,
  ShieldOff,
  Trash2,
  Volume2,
  VolumeX,
} from 'lucide-react'
import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties } from 'react'
import { AppIcon } from '@/components/apps/AppIcon'
import { Button } from '@/components/ui/button'
import type { AppLevel } from '@/lib/appsApi'
import { cn } from '@/lib/utils'
import { VolumeThrottle } from '@/lib/volumeThrottle'

const STATUS: Record<AppLevel['status'], { label: string; dot: string }> = {
  active: { label: 'Active', dot: 'var(--nf-color-feedback-live)' },
  waiting: { label: 'Waiting', dot: 'var(--nf-color-text-tertiary)' },
  excluded: { label: 'Excluded', dot: 'var(--nf-color-text-tertiary)' },
  'no-tap': { label: 'No tap', dot: 'var(--nf-color-feedback-danger)' },
}

interface AppLevelRowProps {
  app: AppLevel
  disabled: boolean
  disabledReason?: string | null
  supportsExclusions: boolean
  /** Hide the activity meter when the tap cannot report per-app peaks. */
  showActivity?: boolean
  maxLevel?: number
  /** Resolves once the level is applied, so the slider can drop its draft. */
  onLevelChange: (level: number) => void | Promise<void>
  onMutedChange: (muted: boolean) => void
  onTogglePin: () => void
  onHide: () => void
  onRemove: () => void
  onOpenExclusions: () => void
}

export function AppLevelRow({
  app,
  disabled,
  disabledReason,
  supportsExclusions,
  showActivity = true,
  maxLevel = 100,
  onLevelChange,
  onMutedChange,
  onTogglePin,
  onHide,
  onRemove,
  onOpenExclusions,
}: AppLevelRowProps) {
  const [menuOpen, setMenuOpen] = useState(false)
  const menuId = useId()
  const reasonId = useId()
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
        'relative grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 gap-y-2.5 px-5 py-3.5 md:grid-cols-[minmax(180px,1fr)_minmax(60px,120px)_minmax(240px,1.4fr)_auto]',
        excluded && 'opacity-75',
      )}
      data-testid={`app-row-${app.identifier}`}
    >
      <div className="flex min-w-0 items-center gap-3">
        <AppIcon
          identifier={app.identifier}
          name={app.name}
          color={app.color}
          initial={app.initial}
          className="h-10 w-10 text-[15px]"
        />
        <div className="min-w-0">
          <p className="truncate text-[14px] font-semibold leading-5">{app.name}</p>
          <p className="flex min-w-0 items-center gap-1.5 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            <span
              className="h-1.5 w-1.5 shrink-0 rounded-full"
              style={{ background: status.dot }}
              aria-hidden="true"
            />
            <span className="shrink-0 text-[var(--nf-color-text-secondary)]">{status.label}</span>
            <span aria-hidden="true">·</span>
            <span className="truncate">{app.identifier}</span>
          </p>
        </div>
      </div>

      <div className="col-span-2 flex items-center md:col-span-1">
        {showActivity && (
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
              className="nf-meter-fill"
              style={{ width: `${app.status === 'waiting' ? 0 : app.activity}%` }}
            />
          </div>
        )}
      </div>

      {excluded ? (
        <p className="col-span-2 flex items-center gap-1.5 text-[12px] text-[var(--nf-color-text-secondary)] md:col-span-1">
          <ShieldOff className="h-3.5 w-3.5" aria-hidden="true" />
          Bypassed · direct path, no gain or DSP
        </p>
      ) : (
        <div className="col-span-2 flex min-w-0 items-center gap-3 md:col-span-1">
          <button
            type="button"
            className="nf-control flex h-8 w-8 shrink-0 items-center justify-center rounded-full text-[var(--nf-color-text-primary)] disabled:opacity-45"
            aria-label={app.muted ? `Unmute ${app.name}` : `Mute ${app.name}`}
            aria-pressed={app.muted}
            aria-describedby={disabledReason ? reasonId : undefined}
            disabled={effectiveDisabled}
            onClick={() => onMutedChange(!app.muted)}
          >
            {app.muted ? (
              <VolumeX className="h-4 w-4" aria-hidden="true" />
            ) : (
              <Volume2 className="h-4 w-4" aria-hidden="true" />
            )}
          </button>
          <label className="sr-only" htmlFor={`level-${app.id}`}>
            {app.name} level
          </label>
          <input
            id={`level-${app.id}`}
            type="range"
            className="nf-range min-w-24 flex-1"
            min={0}
            max={maxLevel}
            step={1}
            value={level}
            disabled={effectiveDisabled}
            aria-label={`${app.name} level`}
            aria-describedby={disabledReason ? reasonId : undefined}
            aria-valuetext={`${level} percent${app.muted ? ', muted' : ''}`}
            style={
              {
                '--range-progress': `${maxLevel > 0 ? Math.min(100, (level / maxLevel) * 100) : 0}%`,
              } as CSSProperties
            }
            onChange={(event) => {
              const next = Number(event.target.value)
              setDraft(next)
              throttle().push(next)
            }}
            onPointerUp={settle}
            onKeyUp={settle}
            onBlur={settle}
          />
          {app.muted ? (
            <span className="w-12 text-right text-[13px] font-semibold text-[var(--nf-color-feedback-danger)]">
              Muted
            </span>
          ) : (
            <span className="w-12 text-right text-[13px] font-semibold tabular-nums">{level}%</span>
          )}
        </div>
      )}

      <div className="col-start-2 row-start-1 flex items-center justify-end md:col-start-auto md:row-start-auto">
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
            className="nf-menu absolute right-3 top-14 z-20 w-60"
          >
            <button
              type="button"
              role="menuitem"
              className="nf-menu-item"
              onClick={() => {
                setMenuOpen(false)
                onOpenExclusions()
              }}
            >
              <ShieldOff className="h-4 w-4" aria-hidden="true" />
              {supportsExclusions ? 'Open exclusions' : 'Why exclusions differ'}
            </button>
            <button
              type="button"
              role="menuitem"
              className="nf-menu-item"
              onClick={() => {
                setMenuOpen(false)
                onTogglePin()
              }}
            >
              {app.pinned ? (
                <PinOff className="h-4 w-4" aria-hidden="true" />
              ) : (
                <Pin className="h-4 w-4" aria-hidden="true" />
              )}
              {app.pinned ? 'Unpin' : 'Pin to the list'}
            </button>
            <button
              type="button"
              role="menuitem"
              className="nf-menu-item"
              onClick={() => {
                setMenuOpen(false)
                onHide()
              }}
            >
              <EyeOff className="h-4 w-4" aria-hidden="true" />
              Hide from the list
            </button>
            {app.changed && (
              <button
                type="button"
                role="menuitem"
                className="nf-menu-item"
                data-danger="true"
                onClick={() => {
                  setMenuOpen(false)
                  onRemove()
                }}
              >
                <Trash2 className="h-4 w-4" aria-hidden="true" />
                Remove app level
              </button>
            )}
          </div>
        )}
      </div>

      {disabledReason && (
        <p id={reasonId} className="nf-meta col-span-2 md:col-span-4">
          {disabledReason}
        </p>
      )}
    </li>
  )
}
