import { AlertTriangle, Pencil } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { StatusBadge } from '@/components/StatusBadge'
import {
  abTag,
  formatBalance,
  formatTrimDb,
  routeModeLabel,
  type OutputRoute,
} from '@/lib/outputsApi'
import { cn } from '@/lib/utils'

export function RouteRow({
  route,
  deviceName,
  active,
  abPair,
  onUse,
  onEdit,
  onRebind,
}: {
  route: OutputRoute
  deviceName: string
  active: boolean
  abPair: string[]
  onUse: () => void
  onEdit: () => void
  onRebind: () => void
}) {
  const tag = abTag(route.id, abPair)
  const unavailable = route.unavailable === true
  return (
    <li
      className={cn(
        'grid grid-cols-[minmax(0,1fr)_auto] gap-x-3 gap-y-2 px-3 py-3 lg:grid-cols-[minmax(180px,1.2fr)_100px_80px_80px_70px_auto] lg:items-center',
        active && 'border-l-2 border-[var(--accent)]',
      )}
      data-testid={`route-row-${route.id}`}
    >
      <div className="flex min-w-0 items-start gap-2">
        <span
          className={cn(
            'mt-1 h-3 w-3 shrink-0 rounded-full border',
            active
              ? 'border-[var(--accent)] bg-[var(--accent)]'
              : 'border-[var(--nf-color-border-strong)]',
          )}
          aria-hidden="true"
        />
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="truncate text-[12px] font-medium">{route.name}</span>
            {tag && (
              <span className="rounded-badge border border-[var(--accent)] px-1 font-mono text-[10px] leading-4 text-[var(--accent)]">
                {tag}
              </span>
            )}
            {active && <StatusBadge label="Used" tone="live" />}
            {unavailable && <StatusBadge label="Unavailable" tone="danger" />}
          </div>
          <p className="font-mono text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
            Outputs {route.leftChannel}–{route.rightChannel} · {deviceName}
          </p>
        </div>
      </div>

      <div className="flex items-center gap-2 lg:block">
        <span className="nf-eyebrow lg:hidden">Mode</span>
        <span className="text-[10px] text-[var(--nf-color-text-secondary)]">
          {routeModeLabel(route.mode)}
        </span>
      </div>
      <div className="flex items-center gap-2 lg:block">
        <span className="nf-eyebrow lg:hidden">Trim</span>
        <span className="font-mono text-[10px]">{formatTrimDb(route.trimDb)}</span>
      </div>
      <div className="flex items-center gap-2 lg:block">
        <span className="nf-eyebrow lg:hidden">Balance</span>
        <span className="font-mono text-[10px]">{formatBalance(route.balance)}</span>
      </div>
      <div className="flex items-center gap-2 lg:block">
        <span className="nf-eyebrow lg:hidden">Compare</span>
        <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
          {tag ?? '—'}
        </span>
      </div>

      <div className="col-start-2 row-start-1 flex items-center justify-end gap-1 lg:col-start-auto lg:row-start-auto">
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label={`Edit ${route.name}`}
          onClick={onEdit}
        >
          <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
        </Button>
        {unavailable ? (
          <Button
            type="button"
            variant="secondary"
            size="sm"
            onClick={onRebind}
            aria-label={`Rebind ${route.name}`}
          >
            <AlertTriangle className="h-3.5 w-3.5" aria-hidden="true" />
            Rebind
          </Button>
        ) : active ? (
          <Button type="button" variant="secondary" size="sm" disabled>
            Used
          </Button>
        ) : (
          <Button type="button" variant="secondary" size="sm" onClick={onUse}>
            Use
          </Button>
        )}
      </div>
    </li>
  )
}
