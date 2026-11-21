import { AlertTriangle } from 'lucide-react'
import { useState, type CSSProperties } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import {
  ROUTE_MODES,
  formatBalance,
  formatTrimDb,
  type AudioDevice,
  type OutputRoute,
  type RouteDraft,
  type RouteMode,
} from '@/lib/outputsApi'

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
  onClose,
  onSave,
  onDelete,
}: {
  route: OutputRoute | null
  devices: AudioDevice[]
  routes: OutputRoute[]
  activeOutputId: string | null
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
  const maxChannel = device?.channels ?? 2
  const nameError = draft.name.trim() === '' ? 'Give the route a name.' : null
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
  const valid = !nameError && !channelError && Boolean(device)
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
        route
          ? `${route.name} · ${device?.name ?? 'missing device'} · outputs ${route.leftChannel}–${route.rightChannel}`
          : 'Routes are channel mappings on one device. A stereo route is created when you choose an output.'
      }
      eyebrow="Routes"
      onClose={onClose}
      testId="route-editor"
      closeLabel="Close route editor"
      widthClass="max-w-[520px]"
      footer={
        <>
          <Button
            type="button"
            variant="destructive"
            className="mr-auto"
            disabled={!route || lastRoute || busy}
            title={lastRoute ? 'The last route cannot be deleted.' : undefined}
            onClick={() => {
              if (route) onDelete(route)
            }}
          >
            Delete route
          </Button>
          <Button type="button" variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button type="button" disabled={!valid || busy} onClick={() => void submit()}>
            {busy ? 'Saving…' : 'Save'}
          </Button>
        </>
      }
    >
      <div className="grid gap-3">
        <div>
          <label htmlFor="route-name" className="nf-eyebrow">
            Name
          </label>
          <input
            id="route-name"
            data-autofocus
            className="mt-1 flex h-8 w-full rounded-control border border-[var(--nf-color-border-strong)] bg-card px-2.5 text-[12px] text-foreground"
            value={draft.name}
            placeholder="Main Monitors"
            aria-invalid={Boolean(nameError)}
            onChange={(event) => patch({ name: event.target.value })}
          />
        </div>

        <div>
          <label htmlFor="route-device" className="nf-eyebrow">
            Device
          </label>
          <select
            id="route-device"
            className="mt-1 h-8 w-full rounded-control border border-[var(--nf-color-border-strong)] bg-card px-2 text-[11px] text-foreground"
            value={draft.deviceId}
            onChange={(event) => {
              setDeviceChanged(true)
              patch({ deviceId: event.target.value, leftChannel: 1, rightChannel: 2 })
            }}
          >
            {outputs.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.name} · {entry.channels} channels
              </option>
            ))}
          </select>
          {deviceChanged && (
            <p className="mt-1 flex items-center gap-1.5 font-mono text-[10px] text-[var(--nf-color-feedback-warning)]">
              <AlertTriangle
                className="h-3 w-3 text-[var(--nf-color-feedback-warning)]"
                aria-hidden="true"
              />
              Channels reset to 1–2 because the device changed.
            </p>
          )}
        </div>

        <div className="grid grid-cols-3 gap-2">
          <div>
            <label htmlFor="route-left" className="nf-eyebrow">
              Channels L
            </label>
            <select
              id="route-left"
              className="mt-1 h-8 w-full rounded-control border border-[var(--nf-color-border-strong)] bg-card px-1.5 text-[11px] text-foreground"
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
            <label htmlFor="route-right" className="nf-eyebrow">
              R
            </label>
            <select
              id="route-right"
              className="mt-1 h-8 w-full rounded-control border border-[var(--nf-color-border-strong)] bg-card px-1.5 text-[11px] text-foreground"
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
            <label htmlFor="route-mode" className="nf-eyebrow">
              Mode
            </label>
            <select
              id="route-mode"
              className="mt-1 h-8 w-full rounded-control border border-[var(--nf-color-border-strong)] bg-card px-1.5 text-[11px] text-foreground"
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
          <p className="flex items-start gap-1.5 rounded-field bg-[var(--nf-color-feedback-warning-surface)] px-2.5 py-1.5 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]">
            <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            Left-only and right-only silence the other channel; they do not duplicate it.
          </p>
        )}

        <div>
          <div className="flex items-baseline justify-between gap-2">
            <label htmlFor="route-trim" className="nf-eyebrow">
              Trim
            </label>
            <span className="font-mono text-[10px] tabular-nums">{formatTrimDb(draft.trimDb)}</span>
          </div>
          <input
            id="route-trim"
            type="range"
            className="nf-range"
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
            <p className="font-mono text-[10px] text-[var(--nf-color-feedback-warning)]">
              Positive trim raises the output level; watch the safety headroom.
            </p>
          )}
        </div>

        <div>
          <div className="flex items-baseline justify-between gap-2">
            <label htmlFor="route-balance" className="nf-eyebrow">
              Balance
            </label>
            <span className="font-mono text-[10px] tabular-nums">
              {formatBalance(draft.balance)}
            </span>
          </div>
          <input
            id="route-balance"
            type="range"
            className="nf-range"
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
          <p className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            A balance control is not a substitute for speaker placement.
          </p>
        </div>

        {duplicate && (
          <p className="flex items-center gap-1.5 font-mono text-[10px] text-[var(--nf-color-feedback-warning)]">
            <AlertTriangle className="h-3 w-3" aria-hidden="true" />
            Another route already uses outputs {draft.leftChannel}–{draft.rightChannel} on this
            device.
          </p>
        )}
        {nameError && (
          <p className="text-[10px] text-[var(--nf-color-feedback-danger)]">{nameError}</p>
        )}
        {channelError && (
          <p className="text-[10px] text-[var(--nf-color-feedback-danger)]">{channelError}</p>
        )}
        {error && (
          <p role="alert" className="text-[10px] text-[var(--nf-color-feedback-danger)]">
            {error}
          </p>
        )}
        {!route && !duplicate && (
          <p className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            Changes rebuild the session with a 30 ms fade.
          </p>
        )}
      </div>
    </AccessibleDialog>
  )
}
