import { AlertTriangle, Plus } from 'lucide-react'
import { useRef, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { RebindDialog } from '@/components/outputs/OutputDialogs'
import { RouteEditorSheet } from '@/components/outputs/RouteEditorSheet'
import { RouteRow } from '@/components/outputs/RouteRow'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  deleteRoute,
  playingGroup,
  saveRoute,
  setComparePair,
  setActiveRoute,
  switchPair,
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
  const [pairNote, setPairNote] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const latestPairWrite = useRef(0)

  const run = async (action: () => Promise<OutputsState>, notice?: string) => {
    try {
      onState(await action())
      if (notice) onNotice(notice)
    } catch (error) {
      setPairNote(messageOf(error))
    }
  }

  const togglePair = (routeId: string, checked: boolean) => {
    let next = checked
      ? [...state.comparePair.filter((entry) => entry !== routeId), routeId]
      : state.comparePair.filter((entry) => entry !== routeId)
    let replaced: string | null = null
    if (next.length > 2) {
      replaced = next[0]
      next = next.slice(1)
    }
    if (next.length === 2) {
      setPairNote(
        replaced
          ? `${state.routes.find((entry) => entry.id === replaced)?.name ?? 'The oldest route'} was replaced in the pair.`
          : null,
      )
    } else {
      setPairNote('Select exactly two routes to enable Compare.')
    }
    const previous = state
    onState({ ...state, comparePair: next })
    // A quick second click must not be undone by the first one's answer.
    const write = ++latestPairWrite.current
    void setComparePair(next).then(
      (saved) => {
        if (write === latestPairWrite.current) onState(saved)
      },
      (error: unknown) => {
        if (write !== latestPairWrite.current) return
        onState(previous)
        setPairNote(messageOf(error))
      },
    )
  }

  const nonStereo = state.routes.filter((route) => route.mode !== 'stereo')
  // A playing group uses no route, so each one can be chosen.
  const activeId = playingGroup(state) ? null : state.activeRouteId
  const active = state.routes.find((route) => route.id === activeId) ?? null
  const suggested = rebinding
    ? state.devices.find(
        (device) =>
          device.kind === 'output' && device.connected && device.id !== rebinding.deviceId,
      )
    : undefined
  // The route keeps its channels on a device that has them.
  const suggestion =
    rebinding && suggested
      ? {
          device: suggested,
          channels:
            Math.max(rebinding.leftChannel, rebinding.rightChannel) <= suggested.channels
              ? ([rebinding.leftChannel, rebinding.rightChannel] as const)
              : ([1, Math.min(2, suggested.channels)] as const),
        }
      : null
  const pairMissing = state.routes.some(
    (route) => route.unavailable && state.comparePair.includes(route.id),
  )
  const pairReason =
    state.comparePair.length !== 2
      ? 'Select exactly two routes to enable Compare.'
      : pairMissing
        ? 'A route of the pair is unavailable.'
        : undefined

  return (
    <div className="mt-5">
      <div className="flex flex-wrap items-center justify-between gap-2 px-1">
        <div>
          <h2 className="text-[15px] font-semibold">Routes</h2>
          <p className="nf-meta mt-0.5">
            {state.routes.length} routes ·{' '}
            {active
              ? `${active.name} ${active.unavailable ? 'unavailable' : 'active'}`
              : 'none active'}{' '}
            · Compare {pairReason ? 'not ready' : 'ready'}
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
        <p role="status" className="nf-note mt-3" data-tone="warning">
          <AlertTriangle aria-hidden="true" />
          {nonStereo.length === 1
            ? `${nonStereo[0].name} uses`
            : `${nonStereo.length} routes use`}{' '}
          a non-stereo channel mode. Left-only and right-only silence the other channel.
        </p>
      )}

      <ul
        aria-label="Output routes"
        className="nf-card mt-3 divide-y divide-[var(--nf-ink-line)] overflow-hidden !p-0"
      >
        {state.routes.map((route) => (
          <RouteRow
            key={route.id}
            route={route}
            deviceName={
              state.devices.find((device) => device.id === route.deviceId)?.name ?? 'Missing device'
            }
            active={route.id === activeId}
            comparePair={state.comparePair}
            onUse={() =>
              void run(() => setActiveRoute(route.id), `${route.name} is now the active route.`)
            }
            onEdit={() => setEditor({ route })}
            onRebind={() => setRebinding(route)}
          />
        ))}
      </ul>

      <section className="nf-card mt-4 p-5" aria-labelledby="compare-pair-title">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div>
            <h2 id="compare-pair-title" className="text-[15px] font-semibold">
              Compare pair
            </h2>
            <p className="nf-meta mt-0.5">
              Select exactly two routes. Each keeps its own level. Routes of the same output share
              its correction and EQ.
            </p>
          </div>
          <Button
            type="button"
            size="sm"
            disabled={pairReason !== undefined}
            title={pairReason}
            onClick={() => void run(() => switchPair())}
          >
            Switch
          </Button>
        </div>
        <ul className="mt-3 grid gap-2 sm:grid-cols-2" aria-label="Compare pair candidates">
          {state.routes.map((route) => {
            const id = `compare-${route.id}`
            return (
              <li
                key={route.id}
                className="nf-well flex min-h-10 items-center gap-2.5 px-3 py-2"
                data-selected={state.comparePair.includes(route.id)}
              >
                <Checkbox
                  id={id}
                  checked={state.comparePair.includes(route.id)}
                  onCheckedChange={(checked) => togglePair(route.id, checked === true)}
                />
                <label htmlFor={id} className="flex-1 text-[13px] font-medium">
                  {route.name}
                </label>
                {route.unavailable && (
                  <span className="text-[11.5px] font-medium text-[var(--nf-color-feedback-danger)]">
                    Unavailable
                  </span>
                )}
              </li>
            )
          })}
        </ul>
        {pairNote && (
          <p role="status" className="nf-note mt-3" data-tone="warning">
            <AlertTriangle aria-hidden="true" />
            {pairNote}
          </p>
        )}
      </section>

      <PlatformNote className="mt-3">
        Routes are channel mappings on one device. Groups play one mix on several devices
        (experimental).
      </PlatformNote>

      {editor && (
        <RouteEditorSheet
          route={editor.route}
          devices={state.devices}
          routes={state.routes}
          activeOutputId={state.activeOutputId}
          platform={state.platform}
          onClose={() => setEditor(null)}
          onSave={async (draft: RouteDraft) => {
            const next = await saveRoute(draft)
            onState(next)
            onNotice(draft.id ? 'Route saved.' : 'Route created.')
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
          description="The route is removed, also from its groups. If it is in use, the sound stays on this device and plays on its next route, or on channels 1 and 2."
          eyebrow="Routes"
          onClose={() => setDeleting(null)}
          testId="delete-route-dialog"
          closeLabel="Close delete route"
          widthClass="max-w-[440px]"
          footer={
            <>
              <Button type="button" variant="secondary" onClick={() => setDeleting(null)}>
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
          <p className="text-[12.5px] leading-5 text-[var(--nf-color-text-secondary)]">
            If this is the active route, playback moves to the next available route before deletion.
          </p>
        </AccessibleDialog>
      )}

      {rebinding && (
        <RebindDialog
          route={rebinding}
          device={state.devices.find((device) => device.id === rebinding.deviceId) ?? null}
          suggestion={suggestion}
          onClose={() => setRebinding(null)}
          onUseSuggestion={() => {
            if (!suggestion) return
            const { device, channels } = suggestion
            void run(
              () =>
                saveRoute({
                  id: rebinding.id,
                  name: rebinding.name,
                  deviceId: device.id,
                  leftChannel: channels[0],
                  rightChannel: channels[1],
                  mode: rebinding.mode,
                  trimDb: rebinding.trimDb,
                  balance: rebinding.balance,
                }),
              `${rebinding.name} is rebound to ${device.name} outputs ${channels.join('–')}.`,
            )
            setRebinding(null)
          }}
          onApplyWithoutOutput={() => {
            const connected = state.devices.some(
              (device) => device.id === rebinding.deviceId && device.connected,
            )
            const until = connected
              ? `has outputs ${rebinding.leftChannel}–${rebinding.rightChannel} again`
              : 'returns'
            onNotice(`${rebinding.name} is kept but stays unavailable until the device ${until}.`)
            setRebinding(null)
          }}
        />
      )}
    </div>
  )
}
