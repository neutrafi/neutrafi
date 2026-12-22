import { AlertTriangle, Pencil } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { StatusBadge } from '@/components/StatusBadge'
import {
  pairTag,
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
  comparePair,
  onUse,
  onEdit,
  onRebind,
}: {
  route: OutputRoute
  deviceName: string
  active: boolean
  comparePair: string[]
  onUse: () => void
  onEdit: () => void
  onRebind: () => void
}) {
  const tag = pairTag(route.id, comparePair)
  const unavailable = route.unavailable === true
  return (
    <li
      className={cn(
        'grid grid-cols-[minmax(0,1fr)_auto] gap-x-4 gap-y-2 px-5 py-3.5 lg:grid-cols-[minmax(200px,1.2fr)_110px_80px_80px_70px_132px] lg:items-center',
        active && 'bg-[var(--nf-ink-tint)]',
      )}
      data-testid={`route-row-${route.id}`}
    >
      <div className="flex min-w-0 items-start gap-3">
        <span
          className={cn(
            'mt-1 h-3 w-3 shrink-0 rounded-full border',
            active
              ? 'nf-accent-fill border-transparent'
              : 'border-[color-mix(in_srgb,var(--nf-color-text-primary)_30%,transparent)]',
          )}
          aria-hidden="true"
        />
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="truncate text-[14px] font-semibold leading-5">{route.name}</span>
            {tag && <span className="nf-tag">{tag}</span>}
            {active && !unavailable && <StatusBadge label="In use" tone="live" />}
            {unavailable && <StatusBadge label="Unavailable" tone="danger" />}
          </div>
          <p className="mt-0.5 text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Outputs {route.leftChannel}–{route.rightChannel} · {deviceName}
          </p>
        </div>
      </div>

      <div className="flex items-center gap-2 lg:block">
        <span className="nf-group-label lg:hidden">Mode</span>
        <span className="text-[12px] text-[var(--nf-color-text-secondary)]">
          {routeModeLabel(route.mode)}
        </span>
      </div>
      <div className="flex items-center gap-2 lg:block">
        <span className="nf-group-label lg:hidden">Trim</span>
        <span className="text-[12px] font-medium tabular-nums">{formatTrimDb(route.trimDb)}</span>
      </div>
      <div className="flex items-center gap-2 lg:block">
        <span className="nf-group-label lg:hidden">Balance</span>
        <span className="text-[12px] font-medium tabular-nums">{formatBalance(route.balance)}</span>
      </div>
      <div className="flex items-center gap-2 lg:block">
        <span className="nf-group-label lg:hidden">Compare</span>
        {tag ? (
          <span className="nf-tag">{tag}</span>
        ) : (
          <span className="text-[12px] text-[var(--nf-color-text-tertiary)]">—</span>
        )}
      </div>

      <div className="col-start-2 row-start-1 flex items-center justify-end gap-1.5 lg:col-start-auto lg:row-start-auto">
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
        ) : active ? null : (
          <Button type="button" variant="secondary" size="sm" onClick={onUse}>
            Use
          </Button>
        )}
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label={`Edit ${route.name}`}
          onClick={onEdit}
        >
          <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
        </Button>
      </div>
    </li>
  )
}
