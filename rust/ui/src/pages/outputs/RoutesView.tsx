import { AlertTriangle, Plus } from 'lucide-react'
import { useEffect, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { RebindDialog } from '@/components/outputs/OutputDialogs'
import { RouteEditorSheet } from '@/components/outputs/RouteEditorSheet'
import { RouteRow } from '@/components/outputs/RouteRow'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  deleteRoute,
  saveRoute,
  setAbPair,
  setActiveRoute,
  switchAb,
  type OutputRoute,
  type OutputsState,
  type RouteDraft,
} from '@/lib/outputsApi'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function RoutesView({
  state,
  onState,
  onNotice,
}: {
  state: OutputsState
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
}) {
  const [editor, setEditor] = useState<{ route: OutputRoute | null } | null>(null)
  const [deleting, setDeleting] = useState<OutputRoute | null>(null)
  const [rebinding, setRebinding] = useState<OutputRoute | null>(null)
  const [abDraft, setAbDraft] = useState<string[]>(state.abPair)
  const [abNote, setAbNote] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const pairKey = state.abPair.join('|')

  useEffect(() => {
    const handle = window.setTimeout(() => {
      setAbDraft(state.abPair)
    }, 0)
    return () => window.clearTimeout(handle)
  }, [pairKey, state.abPair])

  const run = async (action: () => Promise<OutputsState>, notice?: string) => {
    try {
      onState(await action())
      if (notice) onNotice(notice)
    } catch (error) {
      setAbNote(messageOf(error))
    }
  }

  const togglePair = (routeId: string, checked: boolean) => {
    let next = checked
      ? [...abDraft.filter((entry) => entry !== routeId), routeId]
      : abDraft.filter((entry) => entry !== routeId)
    let replaced: string | null = null
    if (next.length > 2) {
      replaced = next[0]
      next = next.slice(1)
    }
    setAbDraft(next)
    if (next.length === 2) {
      setAbNote(
        replaced
          ? `${state.routes.find((entry) => entry.id === replaced)?.name ?? 'The oldest route'} was replaced in the pair.`
          : null,
      )
      void run(() => setAbPair(next))
    } else {
      setAbNote('Select exactly two routes to enable Compare.')
    }
  }

  const nonStereo = state.routes.filter((route) => route.mode !== 'stereo')
  const active = state.routes.find((route) => route.id === state.activeRouteId) ?? null

  return (
    <div className="mt-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="text-[12px] font-semibold">Routes</h2>
          <p className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {state.routes.length} routes · {active ? `${active.name} active` : 'none active'} · Compare{' '}
            {abDraft.length === 2 ? 'ready' : 'incomplete'}
          </p>
        </div>
        <Button
          type="button"
          variant="secondary"
          size="sm"
          onClick={() => setEditor({ route: null })}
        >
          <Plus className="h-3.5 w-3.5" aria-hidden="true" />
          New route
        </Button>
      </div>

      {nonStereo.length > 0 && (
        <p
          role="status"
          className="mt-2 flex items-start gap-1.5 rounded-field bg-[var(--nf-color-feedback-warning-surface)] px-2.5 py-2 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]"
        >
          <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
          {nonStereo.length === 1 ? nonStereo[0].name : `${nonStereo.length} routes`} use a
          non-stereo channel mode. Left-only and right-only silence the other channel.
        </p>
      )}

      <ul
        aria-label="Output routes"
        className="nf-card mt-3 divide-y divide-[var(--nf-color-border-subtle)] overflow-hidden"
      >
        {state.routes.map((route) => (
          <RouteRow
            key={route.id}
            route={route}
            deviceName={
              state.devices.find((device) => device.id === route.deviceId)?.name ?? 'Missing device'
            }
            active={route.id === state.activeRouteId}
            abPair={abDraft}
            onUse={() =>
              void run(
                () => setActiveRoute(route.id),
                `${route.name} is now the active route. The session fades through silence.`,
              )
            }
            onEdit={() => setEditor({ route })}
            onRebind={() => setRebinding(route)}
          />
        ))}
      </ul>

      <section className="nf-card mt-3 p-3" aria-labelledby="ab-pair-title">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div>
            <h2 id="ab-pair-title" className="text-[12px] font-semibold">
              Compare pair
            </h2>
            <p className="mt-0.5 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              Select exactly two routes. Each keeps its own level; Correction does not change.
            </p>
          </div>
          <Button
            type="button"
            size="sm"
            disabled={abDraft.length !== 2}
            onClick={() => void run(() => switchAb())}
          >
            Switch
          </Button>
        </div>
        <ul className="mt-2 grid gap-1 sm:grid-cols-2" aria-label="Compare pair candidates">
          {state.routes.map((route) => {
            const id = `ab-${route.id}`
            return (
              <li key={route.id} className="flex items-center gap-2">
                <Checkbox
                  id={id}
                  checked={abDraft.includes(route.id)}
                  onCheckedChange={(checked) => togglePair(route.id, checked === true)}
                />
                <label htmlFor={id} className="text-[11px]">
                  {route.name}
                </label>
                {route.unavailable && (
                  <span className="font-mono text-[10px] text-[var(--nf-color-feedback-danger)]">
                    Unavailable
                  </span>
                )}
              </li>
            )
          })}
        </ul>
        {abNote && (
          <p
            role="status"
            className="mt-2 font-mono text-[10px] text-[var(--nf-color-feedback-warning)]"
          >
            {abNote}
          </p>
        )}
      </section>

      <PlatformNote className="mt-3">
        Routes are channel mappings on one device. Groups play one mix on several devices
        (experimental). Compare fades through silence for 30 ms and never changes Correction.
      </PlatformNote>

      {editor && (
        <RouteEditorSheet
          route={editor.route}
          devices={state.devices}
          routes={state.routes}
          activeOutputId={state.activeOutputId}
          onClose={() => setEditor(null)}
          onSave={async (draft: RouteDraft) => {
            const next = await saveRoute(draft)
            onState(next)
            onNotice(
              draft.id
                ? 'Route saved. Changes rebuild the session with a 30 ms fade.'
                : 'Route created. A 30 ms fade covers the rebuild.',
            )
          }}
          onDelete={(route) => {
            setEditor(null)
            setDeleting(route)
          }}
        />
      )}

      {deleting && (
        <AccessibleDialog
          title={`Delete “${deleting.name}”?`}
          description="The route is removed; its device and channels are not changed. Profiles that referenced it fall back to another route."
          eyebrow="Routes"
          onClose={() => setDeleting(null)}
          testId="delete-route-dialog"
          closeLabel="Close delete route"
          widthClass="max-w-[440px]"
          footer={
            <>
              <Button type="button" variant="ghost" onClick={() => setDeleting(null)}>
                Cancel
              </Button>
              <Button
                type="button"
                variant="destructive"
                disabled={busy}
                onClick={() => {
                  setBusy(true)
                  void run(() => deleteRoute(deleting.id), 'Route deleted.').finally(() => {
                    setBusy(false)
                    setDeleting(null)
                  })
                }}
              >
                Delete
              </Button>
            </>
          }
        >
          <p className="text-[11px] leading-5 text-[var(--nf-color-text-secondary)]">
            If this is the active route, playback moves to the next available route before deletion.
          </p>
        </AccessibleDialog>
      )}

      {rebinding && (
        <RebindDialog
          route={rebinding}
          device={state.devices.find((device) => device.id === rebinding.deviceId) ?? null}
          suggestion={
            state.devices.find(
              (device) =>
                device.kind === 'output' && device.connected && device.id !== rebinding.deviceId,
            ) ?? null
          }
          onClose={() => setRebinding(null)}
          onUseSuggestion={() => {
            const suggestion = state.devices.find(
              (device) =>
                device.kind === 'output' && device.connected && device.id !== rebinding.deviceId,
            )
            if (!suggestion) return
            void run(
              () =>
                saveRoute({
                  id: rebinding.id,
                  name: rebinding.name,
                  deviceId: suggestion.id,
                  leftChannel: 1,
                  rightChannel: Math.min(2, suggestion.channels),
                  mode: rebinding.mode,
                  trimDb: rebinding.trimDb,
                  balance: rebinding.balance,
                }),
              `${rebinding.name} is rebound to ${suggestion.name} outputs 1–2.`,
            )
            setRebinding(null)
          }}
          onApplyWithoutOutput={() => {
            onNotice(`${rebinding.name} is kept but stays unavailable until the device returns.`)
            setRebinding(null)
          }}
        />
      )}
    </div>
  )
}
