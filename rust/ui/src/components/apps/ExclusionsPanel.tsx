import { CircleAlert, Loader2, ShieldOff, Trash2 } from 'lucide-react'
import { useId, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  addExclusion,
  removeExclusion,
  type AppsState,
  type Exclusion,
  type ExclusionStatus,
} from '@/lib/appsApi'
import { STEPPED_ASIDE_REASON } from '@/lib/appsAccess'
import { exclusionsNote, supportsExclusions } from '@/lib/platform'

const QUICK_ADD: ReadonlyArray<{ name: string; identifier: string }> = [
  { name: 'Logic Pro', identifier: 'com.apple.logic10' },
  { name: 'Ableton Live', identifier: 'com.ableton.live' },
  { name: 'REAPER', identifier: 'com.cockos.reaper' },
]

const STATUS_COPY: Record<ExclusionStatus, { label: string; detail: string; tone?: string }> = {
  applied: {
    label: 'Applied',
    detail: 'Direct output · bypasses Neutrafi',
    tone: 'live',
  },
  'not-running': {
    label: 'App not running',
    detail: 'Excluded when it next starts',
  },
  unsupported: {
    label: 'Unsupported',
    detail: 'This build cannot bypass apps',
    tone: 'measuring',
  },
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function ExclusionsPanel({
  state,
  onState,
  onToast,
}: {
  state: AppsState
  onState: (state: AppsState) => void
  onToast: (message: string) => void
}) {
  const [identifier, setIdentifier] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [pendingRemove, setPendingRemove] = useState<Exclusion | null>(null)
  const inputId = useId()
  const platformSupported = supportsExclusions(state.platform)
  const supported = platformSupported && state.capabilities?.exclusions === true
  // Stepped aside, the live tap is stopped, so exclusions cannot take effect.
  const steppedAside = state.steppedAside === true
  const blocked = !supported || steppedAside
  const platformNote = exclusionsNote(state.platform)
  const applied = state.capabilities ? state.capabilities.exclusionsApplied : false
  const disabledReason = steppedAside
    ? STEPPED_ASIDE_REASON
    : !supported
      ? (state.capabilities?.detail ??
        platformNote ??
        'This build cannot exclude apps from the live tap.')
      : undefined
  const statusOf = (app: Exclusion): ExclusionStatus =>
    app.status ?? (supported && applied ? 'applied' : 'unsupported')

  const exclude = async (value: string, name?: string) => {
    if (busy || blocked) return
    setBusy(true)
    setError(null)
    try {
      const next = await addExclusion(value, name)
      onState(next)
      setIdentifier('')
      onToast(`${name ?? value} is now excluded from the live tap.`)
    } catch (caught) {
      setError(messageOf(caught))
    } finally {
      setBusy(false)
    }
  }

  const confirmRemove = async () => {
    if (!pendingRemove) return
    setBusy(true)
    setError(null)
    try {
      const next = await removeExclusion(pendingRemove.id)
      onState(next)
      onToast(`${pendingRemove.name} rejoins Correction after the tap rebuilds.`)
      setPendingRemove(null)
    } catch (caught) {
      setError(messageOf(caught))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="mt-5 grid gap-3">
      <p className="px-1 text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
        Excluded apps keep their original output path and bypass gain and DSP. Everything else is
        processed normally.
      </p>

      {platformNote && (
        <PlatformNote tone="warning" title={`Exclusions are not available on this platform`}>
          {platformNote}
        </PlatformNote>
      )}

      {platformSupported && !applied && (
        <PlatformNote tone="warning" title="Exclusions are not applied on this macOS">
          {state.capabilities?.detail ?? 'This build cannot exclude processes from the system tap.'}
        </PlatformNote>
      )}

      {supported && applied && (
        <p className="nf-meta px-1 leading-4">
          The live tap leaves these process objects out of capture. An app that is not running is
          excluded as soon as it starts.
        </p>
      )}

      <section className="nf-card overflow-hidden" aria-labelledby="exclusions-list-title">
        <div className="flex items-baseline justify-between gap-2 border-b border-[var(--nf-ink-line)] px-5 pb-3 pt-4">
          <h2 id="exclusions-list-title" className="text-[15px] font-semibold">
            Excluded apps
          </h2>
          <span className="nf-meta">{state.exclusions.length} excluded</span>
        </div>
        {state.exclusions.length === 0 ? (
          <div className="p-3">
            <EmptyState
              title="No exclusions"
              body="Exclude a DAW so its playback stays direct. Everything else is processed normally."
              icon={<ShieldOff className="h-5 w-5" aria-hidden="true" />}
              className="min-h-[140px] !rounded-none !border-0 !bg-none !shadow-none"
            />
          </div>
        ) : (
          <ul aria-label="Excluded applications" className="divide-y divide-[var(--nf-ink-line)]">
            {state.exclusions.map((app) => (
              <li
                key={app.id}
                className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 gap-y-1 px-5 py-3 sm:grid-cols-[180px_220px_minmax(0,1fr)_auto]"
              >
                <span className="truncate text-[14px] font-semibold">{app.name}</span>
                <span className="truncate text-[12px] text-[var(--nf-color-text-secondary)]">
                  {app.identifier}
                </span>
                <span className="col-span-2 flex flex-wrap items-center gap-x-2.5 gap-y-1 sm:col-span-1">
                  <span
                    className="nf-badge"
                    data-tone={STATUS_COPY[statusOf(app)].tone}
                    data-testid={`exclusion-status-${app.id}`}
                  >
                    <span className="nf-badge-dot" aria-hidden="true" />
                    {STATUS_COPY[statusOf(app)].label}
                  </span>
                  <span className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">
                    {STATUS_COPY[statusOf(app)].detail}
                  </span>
                </span>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`Remove ${app.name} exclusion`}
                  disabled={busy || blocked}
                  title={disabledReason}
                  onClick={() => setPendingRemove(app)}
                >
                  <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                </Button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="nf-card p-5" aria-labelledby="exclusions-add-title">
        <h2 id="exclusions-add-title" className="text-[15px] font-semibold">
          Add by identifier
        </h2>
        <form
          className="mt-3 flex flex-wrap gap-2"
          onSubmit={(event) => {
            event.preventDefault()
            void exclude(identifier)
          }}
        >
          <label className="sr-only" htmlFor={inputId}>
            Exclusion identifier
          </label>
          <Input
            id={inputId}
            className="min-w-[220px] flex-1"
            placeholder="Identifier, e.g. com.cockos.reaper"
            value={identifier}
            disabled={blocked || busy}
            title={disabledReason}
            aria-describedby={`${inputId}-help`}
            onChange={(event) => {
              setIdentifier(event.target.value)
              setError(null)
            }}
          />
          <Button
            type="submit"
            variant="secondary"
            disabled={blocked || busy || !identifier.trim()}
            title={disabledReason ?? (identifier.trim() ? undefined : 'Enter an identifier first.')}
          >
            {busy ? <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" /> : null}
            Exclude
          </Button>
        </form>
        <p id={`${inputId}-help`} className="nf-meta mt-2 leading-4">
          Applies to the live tap immediately when the app is running. Duplicate IDs are a no-op.
        </p>
        {platformSupported && (
          <div className="mt-4 flex flex-wrap items-center gap-2">
            <span className="nf-group-label mr-1">Quick add</span>
            {QUICK_ADD.map((app) => (
              <Button
                key={app.identifier}
                type="button"
                variant="secondary"
                size="sm"
                disabled={busy || blocked}
                title={disabledReason}
                onClick={() => void exclude(app.identifier, app.name)}
              >
                {app.name}
              </Button>
            ))}
            <span className="nf-meta">Edition variants share the same identifier.</span>
          </div>
        )}
        {error && (
          <p role="alert" className="nf-note mt-3" data-tone="danger">
            <CircleAlert aria-hidden="true" />
            {error}
          </p>
        )}
      </section>

      <PlatformNote title="Why exclude a DAW?">
        An excluded app is not processed at all: no correction, no EQ tools and no per-app level.
        Its playback still uses the device directly.
      </PlatformNote>

      {pendingRemove && (
        <AccessibleDialog
          title={`Remove “${pendingRemove.name}” exclusion?`}
          description="Its audio will be processed again. Restart playback if you don’t hear a change."
          eyebrow="Exclusions"
          onClose={() => setPendingRemove(null)}
          testId="remove-exclusion-dialog"
          closeLabel="Close remove exclusion"
          footer={
            <>
              <Button type="button" variant="secondary" onClick={() => setPendingRemove(null)}>
                Cancel
              </Button>
              <Button
                type="button"
                variant="destructive"
                disabled={busy}
                onClick={() => void confirmRemove()}
              >
                Remove
              </Button>
            </>
          }
        >
          <p className="text-[12.5px] leading-5 text-[var(--nf-color-text-secondary)]">
            {pendingRemove.identifier} rejoins Neutrafi after the tap rebuilds.
          </p>
        </AccessibleDialog>
      )}
    </div>
  )
}
