import { Cable, FlaskConical, RefreshCw, SlidersHorizontal, Volume2 } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { MockPlatformSwitch } from '@/components/apps/MockPlatformSwitch'
import { Button } from '@/components/ui/button'
import { DevicesView } from '@/pages/outputs/DevicesView'
import { GroupsView } from '@/pages/outputs/GroupsView'
import { RoutesView } from '@/pages/outputs/RoutesView'
import {
  getOutputsState,
  startDeviceWatch,
  subscribeDeviceChanges,
  type OutputsState,
} from '@/lib/outputsApi'
import { resolvePlatform } from '@/lib/platform'
import { cn } from '@/lib/utils'

type OutputsView = 'devices' | 'routes' | 'groups'

const VIEWS: ReadonlyArray<{
  id: OutputsView
  label: string
  icon: typeof Volume2
}> = [
  { id: 'devices', label: 'Devices', icon: Volume2 },
  { id: 'routes', label: 'Routes & Compare', icon: Cable },
  { id: 'groups', label: 'Groups', icon: FlaskConical },
]

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function OutputsPage() {
  const [state, setState] = useState<OutputsState | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [view, setView] = useState<OutputsView>('devices')
  const [notice, setNotice] = useState<string | null>(null)
  const platform = state?.platform ?? resolvePlatform()

  const load = useCallback(async () => {
    setLoading(true)
    setError(null)
    try {
      setState(await getOutputsState())
    } catch (caught) {
      setError(messageOf(caught))
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    const handle = window.setTimeout(() => {
      void load()
    }, 0)
    return () => window.clearTimeout(handle)
  }, [load])

  const reload = async () => {
    await load()
  }

  /** Refresh without replacing the page with the loading skeleton. */
  const refresh = useCallback(async () => {
    try {
      setState(await getOutputsState())
      setError(null)
    } catch (caught) {
      setError(messageOf(caught))
    }
  }, [])

  useEffect(() => {
    let cancelled = false
    let unlisten: () => void = () => {}
    void (async () => {
      await startDeviceWatch()
      const stop = await subscribeDeviceChanges(() => {
        if (!cancelled) void refresh()
      })
      if (cancelled) stop()
      else unlisten = stop
    })()
    return () => {
      cancelled = true
      unlisten()
    }
  }, [refresh])

  return (
    <div className="nf-page">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Outputs</h1>
          <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            Pick the device, map channels to routes, and keep a Compare pair for monitoring. Sample
            rates stay read-only except on macOS.
          </p>
        </div>
        <div className="nf-segmented" role="group" aria-label="Outputs sections">
          {VIEWS.map((entry) => {
            const Icon = entry.icon
            return (
              <button
                key={entry.id}
                type="button"
                className="nf-segment inline-flex items-center gap-1.5"
                aria-pressed={view === entry.id}
                onClick={() => setView(entry.id)}
              >
                <Icon className="h-3 w-3" aria-hidden="true" />
                {entry.label}
              </button>
            )
          })}
        </div>
      </div>

      {notice && (
        <div
          role="status"
          aria-live="polite"
          className="mt-3 flex items-center gap-2 rounded-field border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-overlay)] px-3 py-2 text-[10px] text-[var(--nf-color-text-secondary)]"
        >
          <SlidersHorizontal
            className="h-3.5 w-3.5 shrink-0 text-[var(--accent)]"
            aria-hidden="true"
          />
          <span className="flex-1">{notice}</span>
          <button
            type="button"
            className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)] hover:text-foreground"
            onClick={() => setNotice(null)}
          >
            Dismiss
          </button>
        </div>
      )}

      {error && (
        <div
          role="alert"
          className="mt-3 flex flex-wrap items-center gap-2 rounded-field border border-[var(--nf-color-border-default)] bg-[var(--nf-color-feedback-danger-surface)] px-3 py-2 text-[10px] text-[var(--nf-color-feedback-danger)]"
        >
          <span className="min-w-0 flex-1">{error}</span>
          <Button type="button" variant="secondary" size="sm" onClick={() => void load()}>
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            Retry
          </Button>
        </div>
      )}

      {loading && !state ? (
        <div className="mt-4 space-y-2" aria-busy="true">
          {[0, 1, 2, 3].map((row) => (
            <div
              key={row}
              className={cn(
                'flex items-center gap-3 rounded-panel border border-[var(--nf-color-border-subtle)] px-3 py-4',
                'bg-[var(--nf-color-surface-raised)]',
              )}
            >
              <span className="h-7 w-7 animate-pulse rounded-field bg-[var(--nf-color-surface-sunken)]" />
              <div className="flex-1 space-y-1.5">
                <span className="block h-3 w-40 animate-pulse rounded bg-[var(--nf-color-surface-sunken)]" />
                <span className="block h-2 w-64 animate-pulse rounded bg-[var(--nf-color-surface-sunken)]" />
              </div>
              <span className="h-6 w-24 animate-pulse rounded-control bg-[var(--nf-color-surface-sunken)]" />
            </div>
          ))}
          <span className="sr-only">Loading audio devices</span>
        </div>
      ) : state ? (
        <>
          {view === 'devices' && (
            <DevicesView state={state} onState={setState} onNotice={setNotice} onReload={reload} />
          )}
          {view === 'routes' && (
            <RoutesView state={state} onState={setState} onNotice={setNotice} />
          )}
          {view === 'groups' && (
            <GroupsView state={state} onState={setState} onNotice={setNotice} onReload={reload} />
          )}
        </>
      ) : null}

      <MockPlatformSwitch platform={platform} />
    </div>
  )
}
