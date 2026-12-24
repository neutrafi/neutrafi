import { AlertTriangle } from 'lucide-react'
import { useState, type CSSProperties } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  ROUTE_MODES,
  formatBalance,
  formatTrimDb,
  type AudioDevice,
  type OutputRoute,
  type RouteDraft,
  type RouteMode,
} from '@/lib/outputsApi'
import type { Platform } from '@/lib/platform'

/** `CORRECTED_CHANNELS` in `nf-audio-windows`: the effect passes wider formats on as they are. */
const WINDOWS_MAX_CHANNELS = 8

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

function initialDraft(
  route: OutputRoute | null,
  devices: AudioDevice[],
  activeOutputId: string | null,
): RouteDraft {
  if (route) {
    return {
      id: route.id,
      name: route.name,
      deviceId: route.deviceId,
      leftChannel: route.leftChannel,
      rightChannel: route.rightChannel,
      mode: route.mode,
      trimDb: route.trimDb,
      balance: route.balance,
    }
  }
  const device =
    devices.find((entry) => entry.id === activeOutputId && entry.connected) ??
    devices.find((entry) => entry.kind === 'output' && entry.connected)
  return {
    name: '',
    deviceId: device?.id ?? '',
    leftChannel: 1,
    rightChannel: 2,
    mode: 'stereo',
    trimDb: 0,
    balance: 0,
  }
}

export function RouteEditorSheet({
  route,
  devices,
  routes,
  activeOutputId,
  platform,
  onClose,
  onSave,
  onDelete,
}: {
  route: OutputRoute | null
  devices: AudioDevice[]
  routes: OutputRoute[]
  activeOutputId: string | null
  platform: Platform
  onClose: () => void
  onSave: (draft: RouteDraft) => Promise<void>
  onDelete: (route: OutputRoute) => void
}) {
  const outputs = devices.filter((device) => device.kind === 'output' && device.connected)
  const [draft, setDraft] = useState<RouteDraft>(() => initialDraft(route, devices, activeOutputId))
  const [deviceChanged, setDeviceChanged] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const device = outputs.find((entry) => entry.id === draft.deviceId)
  // Without its device, a route still shows the channels it has.
  const maxChannel = device?.channels ?? Math.max(2, draft.leftChannel, draft.rightChannel)
  const nameError = draft.name.trim() === '' ? 'Give the route a name.' : null
  const deviceError = device ? null : 'Choose a connected output.'
  const channelError =
    draft.leftChannel === draft.rightChannel
      ? 'Choose different channels for left and right.'
      : null
  const duplicate =
    !route &&
    routes.some(
      (entry) =>
        entry.deviceId === draft.deviceId &&
        entry.leftChannel === draft.leftChannel &&
        entry.rightChannel === draft.rightChannel,
    )
  const valid = !nameError && !deviceError && !channelError
  const lastRoute = routes.length <= 1

  const patch = (next: Partial<RouteDraft>) => {
    setDraft((current) => ({ ...current, ...next }))
    setError(null)
  }

  const submit = async () => {
    if (!valid) return
    setBusy(true)
    setError(null)
    try {
      await onSave(draft)
      onClose()
    } catch (caught) {
      setError(messageOf(caught))
    } finally {
      setBusy(false)
    }
  }

  return (
    <AccessibleDialog
      title={route ? 'Edit route' : 'New route'}
      description={
        route ? (
          <>
            <bdi>{route.name}</bdi> · <bdi>{device?.name ?? 'missing device'}</bdi> · outputs{' '}
            {route.leftChannel}–{route.rightChannel}
          </>
        ) : (
          'Routes are channel mappings on one device. A stereo route is created when you choose an output.'
        )
      }
      eyebrow="Routes"
      onClose={onClose}
      testId="route-editor"
      closeLabel="Close route editor"
      widthClass="max-w-[520px]"
      footer={
        <>
          {route && (
            <Button
              type="button"
              variant="destructive"
              className="mr-auto"
              disabled={lastRoute || busy}
              title={lastRoute ? 'The last route cannot be deleted.' : undefined}
              onClick={() => onDelete(route)}
            >
              Delete route
            </Button>
          )}
          <Button type="button" variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="button" disabled={!valid || busy} onClick={() => void submit()}>
            {busy ? 'Saving…' : 'Save'}
          </Button>
        </>
      }
    >
      <div className="grid gap-4">
        <div>
          <label htmlFor="route-name" className="nf-group-label">
            Name
          </label>
          <Input
            id="route-name"
            data-autofocus
            className="mt-1.5"
            value={draft.name}
            placeholder="Main Monitors"
            aria-invalid={Boolean(nameError)}
            onChange={(event) => patch({ name: event.target.value })}
          />
        </div>

        <div>
          <label htmlFor="route-device" className="nf-group-label">
            Device
          </label>
          <select
            id="route-device"
            className="nf-select mt-1.5 w-full"
            value={draft.deviceId}
            onChange={(event) => {
              setDeviceChanged(true)
              patch({ deviceId: event.target.value, leftChannel: 1, rightChannel: 2 })
            }}
          >
            {!device && (
              <option value={draft.deviceId} disabled>
                {devices.find((entry) => entry.id === draft.deviceId)?.name ?? 'Missing device'} ·
                not connected
              </option>
            )}
            {outputs.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.name} · {entry.channels} channels
              </option>
            ))}
          </select>
          {deviceChanged && (
            <p className="mt-1.5 flex items-center gap-1.5 text-[12px] text-[var(--nf-color-feedback-warning)]">
              <AlertTriangle className="h-3.5 w-3.5" aria-hidden="true" />
              Channels reset to 1–2 because the device changed.
            </p>
          )}
          {platform === 'win' && maxChannel > WINDOWS_MAX_CHANNELS && (
            <p className="mt-1.5 flex items-center gap-1.5 text-[12px] text-[var(--nf-color-feedback-warning)]">
              <AlertTriangle className="h-3.5 w-3.5" aria-hidden="true" />
              On Windows, Neutrafi cannot change the sound of an output with more than{' '}
              {WINDOWS_MAX_CHANNELS} channels. This route has no effect.
            </p>
          )}
        </div>

        <div className="grid grid-cols-3 gap-3">
          <div>
            <label htmlFor="route-left" className="nf-group-label">
              Channels L
            </label>
            <select
              id="route-left"
              className="nf-select mt-1.5 w-full"
              value={draft.leftChannel}
              onChange={(event) => patch({ leftChannel: Number(event.target.value) })}
            >
              {Array.from({ length: maxChannel }, (_, index) => index + 1).map((channel) => (
                <option key={channel} value={channel}>
                  {channel}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label htmlFor="route-right" className="nf-group-label">
              R
            </label>
            <select
              id="route-right"
              className="nf-select mt-1.5 w-full"
              value={draft.rightChannel}
              onChange={(event) => patch({ rightChannel: Number(event.target.value) })}
            >
              {Array.from({ length: maxChannel }, (_, index) => index + 1).map((channel) => (
                <option key={channel} value={channel}>
                  {channel}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label htmlFor="route-mode" className="nf-group-label">
              Mode
            </label>
            <select
              id="route-mode"
              className="nf-select mt-1.5 w-full"
              value={draft.mode}
              onChange={(event) => patch({ mode: event.target.value as RouteMode })}
            >
              {ROUTE_MODES.map((mode) => (
                <option key={mode.value} value={mode.value}>
                  {mode.label}
                </option>
              ))}
            </select>
          </div>
        </div>

        {draft.mode !== 'stereo' && (
          <p className="nf-note" data-tone="warning">
            <AlertTriangle aria-hidden="true" />
            Left-only and right-only silence the other channel; they do not duplicate it.
          </p>
        )}

        <div>
          <div className="flex items-baseline justify-between gap-2">
            <label htmlFor="route-trim" className="nf-group-label">
              Trim
            </label>
            <span className="text-[13px] font-semibold tabular-nums">
              {formatTrimDb(draft.trimDb)}
            </span>
          </div>
          <input
            id="route-trim"
            type="range"
            className="nf-range mt-2 w-full"
            min={-24}
            max={12}
            step={0.1}
            value={draft.trimDb}
            aria-label="Route trim"
            aria-valuetext={`${formatTrimDb(draft.trimDb)} calibration trim`}
            style={
              {
                '--range-progress': `${((draft.trimDb + 24) / 36) * 100}%`,
              } as CSSProperties
            }
            onChange={(event) => patch({ trimDb: Number(event.target.value) })}
          />
          {draft.trimDb > 0 && (
            <p className="mt-1.5 text-[12px] text-[var(--nf-color-feedback-warning)]">
              A positive trim makes this output louder. The limiter keeps it from clipping.
            </p>
          )}
        </div>

        <div>
          <div className="flex items-baseline justify-between gap-2">
            <label htmlFor="route-balance" className="nf-group-label">
              Balance
            </label>
            <span className="text-[13px] font-semibold tabular-nums">
              {formatBalance(draft.balance)}
            </span>
          </div>
          <input
            id="route-balance"
            type="range"
            className="nf-range mt-2 w-full"
            min={-50}
            max={50}
            step={1}
            value={draft.balance}
            aria-label="Route balance"
            aria-valuetext={`${formatBalance(draft.balance)} balance`}
            style={
              {
                '--range-progress': `${((draft.balance + 50) / 100) * 100}%`,
              } as CSSProperties
            }
            onChange={(event) => patch({ balance: Number(event.target.value) })}
          />
          <p className="nf-meta mt-1.5">
            A balance control is not a substitute for speaker placement.
          </p>
        </div>

        {duplicate && (
          <p className="nf-note" data-tone="warning">
            <AlertTriangle aria-hidden="true" />
            Another route already uses outputs {draft.leftChannel}–{draft.rightChannel} on this
            device.
          </p>
        )}
        {/* The line stays when it is empty: a centred dialog that changes its height moves its buttons. */}
        <p
          role={error ? 'alert' : undefined}
          className="min-h-[18px] text-[12px] leading-[18px] text-[var(--nf-color-feedback-danger)]"
        >
          {error ?? nameError ?? deviceError ?? channelError}
        </p>
      </div>
    </AccessibleDialog>
  )
}
