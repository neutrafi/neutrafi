import { Loader2, ShieldOff, Trash2 } from 'lucide-react'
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
import { exclusionsNote, supportsExclusions } from '@/lib/platform'
import { cn } from '@/lib/utils'

const QUICK_ADD: ReadonlyArray<{ name: string; identifier: string }> = [
  { name: 'Logic Pro', identifier: 'com.apple.logic10' },
  { name: 'Ableton Live', identifier: 'com.ableton.live' },
  { name: 'REAPER', identifier: 'com.cockos.reaper' },
]

const STATUS_COPY: Record<ExclusionStatus, { label: string; detail: string; className: string }> = {
  applied: {
    label: 'Applied',
    detail: 'Direct output · bypasses Neutrafi',
    className: 'text-[var(--nf-color-feedback-live)]',
  },
  'not-running': {
    label: 'App not running',
    detail: 'Excluded when it next starts',
    className: 'text-[var(--nf-color-text-secondary)]',
  },
  unsupported: {
    label: 'Unsupported',
    detail: 'This build cannot bypass apps',
    className: 'text-[var(--nf-color-feedback-warning)]',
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
  const supported = supportsExclusions(state.platform)
  const platformNote = exclusionsNote(state.platform)
  const applied = state.capabilities ? state.capabilities.exclusionsApplied : false
  const statusOf = (app: Exclusion): ExclusionStatus =>
    app.status ?? (applied ? 'applied' : 'unsupported')

  const exclude = async (value: string, name?: string) => {
    if (busy || !supported) return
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
    <div className="mt-4 grid gap-3">
      <p className="text-[12px] leading-5 text-[var(--nf-color-text-secondary)]">
        Excluded apps keep their original output path and bypass gain and DSP. Everything else is
        processed normally.
      </p>

      {platformNote && (
        <PlatformNote tone="warning" title={`Exclusions are not available on this platform`}>
          {platformNote}
        </PlatformNote>
      )}

      {!applied && supported && (
        <PlatformNote tone="warning" title="Exclusions are not applied on this macOS">
          {state.capabilities?.detail ??
            'This build cannot exclude processes from the system tap. The list is saved for a newer build.'}
        </PlatformNote>
      )}

      {applied && (
        <p className="font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          The live tap leaves these process objects out of capture. An app that is not running is
          excluded as soon as it starts.
        </p>
      )}

      <section className="nf-card overflow-hidden" aria-labelledby="exclusions-list-title">
        <div className="flex items-center justify-between gap-2 border-b border-[var(--nf-color-border-subtle)] px-3 py-2">
          <h2 id="exclusions-list-title" className="text-[12px] font-semibold">
            Excluded apps
          </h2>
          <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {state.exclusions.length} excluded
          </span>
        </div>
        {state.exclusions.length === 0 ? (
          <div className="p-3">
            <EmptyState
              title="No exclusions"
              body="Exclude a DAW so its playback stays direct. Everything else is processed normally."
              icon={<ShieldOff className="h-5 w-5" aria-hidden="true" />}
              className="min-h-[140px]"
            />
          </div>
        ) : (
          <ul
            aria-label="Excluded applications"
            className="divide-y divide-[var(--nf-color-border-subtle)]"
          >
            {state.exclusions.map((app) => (
              <li
                key={app.id}
                className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-3 py-2.5 sm:grid-cols-[180px_220px_minmax(0,1fr)_auto]"
              >
                <span className="truncate text-[12px] font-medium">{app.name}</span>
                <span className="truncate font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                  {app.identifier}
                </span>
                <span className="col-span-2 flex flex-col gap-0.5 sm:col-span-1">
                  <span
                    className={cn(
                      'font-mono text-[10px] font-medium',
                      STATUS_COPY[statusOf(app)].className,
                    )}
                    data-testid={`exclusion-status-${app.id}`}
                  >
                    {STATUS_COPY[statusOf(app)].label}
                  </span>
                  <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                    {STATUS_COPY[statusOf(app)].detail}
                  </span>
                </span>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`Remove ${app.name} exclusion`}
                  disabled={busy}
                  onClick={() => setPendingRemove(app)}
                >
                  <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                </Button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="nf-card p-3" aria-labelledby="exclusions-add-title">
        <h2 id="exclusions-add-title" className="nf-eyebrow">
          Add by identifier
        </h2>
        <form
          className="mt-2 flex flex-wrap gap-2"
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
            disabled={!supported || busy}
            aria-describedby={`${inputId}-help`}
            onChange={(event) => {
              setIdentifier(event.target.value)
              setError(null)
            }}
          />
          <Button
            type="submit"
            variant="secondary"
            disabled={!supported || busy || !identifier.trim()}
          >
            {busy ? <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" /> : null}
            Exclude
          </Button>
        </form>
        <p
          id={`${inputId}-help`}
          className="mt-1.5 font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]"
        >
          Applies to the live tap immediately when the app is running. Duplicate IDs are a no-op.
        </p>
        {supported && (
          <div className="mt-2 flex flex-wrap items-center gap-2">
            <span className="nf-eyebrow">Quick add</span>
            {QUICK_ADD.map((app) => (
              <Button
                key={app.identifier}
                type="button"
                variant="secondary"
                size="xs"
                disabled={busy}
                onClick={() => void exclude(app.identifier, app.name)}
              >
                {app.name}
              </Button>
            ))}
            <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              Edition variants share the same identifier.
            </span>
          </div>
        )}
        {error && (
          <p
            role="alert"
            className={cn(
              'mt-2 rounded-field px-2.5 py-1.5 text-[10px]',
              'bg-[var(--nf-color-feedback-danger-surface)] text-[var(--nf-color-feedback-danger)]',
            )}
          >
            {error}
          </p>
        )}
      </section>

      <PlatformNote title="Why exclude a DAW?">
        An excluded app is not processed at all: no correction, no tone tools and no per-app level.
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
              <Button type="button" variant="ghost" onClick={() => setPendingRemove(null)}>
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
          <p className="text-[11px] leading-5 text-[var(--nf-color-text-secondary)]">
            {pendingRemove.identifier} rejoins Neutrafi after the tap rebuilds.
          </p>
        </AccessibleDialog>
      )}
    </div>
  )
}
