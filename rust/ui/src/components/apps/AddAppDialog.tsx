import { Plus, Search } from 'lucide-react'
import { useId, useMemo, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  addApp,
  runningAppsFor,
  type AddAppInput,
  type AppsState,
  type RunningApp,
} from '@/lib/appsApi'
import { cn } from '@/lib/utils'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function AddAppDialog({
  state,
  onClose,
  onAdded,
}: {
  state: AppsState
  onClose: () => void
  onAdded: (state: AppsState) => void
}) {
  const [search, setSearch] = useState('')
  const [identifier, setIdentifier] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const titleId = useId()
  const full = state.apps.length >= state.maxApps
  const atLimitReason = full ? `You can add up to ${state.maxApps} apps.` : null
  const added = useMemo(
    () => new Set(state.apps.map((app) => app.identifier.toLowerCase())),
    [state.apps],
  )
  const running = useMemo(() => {
    const query = search.trim().toLowerCase()
    return runningAppsFor(state)
      .filter((app) => !added.has(app.identifier.toLowerCase()))
      .filter(
        (app) =>
          !query ||
          app.name.toLowerCase().includes(query) ||
          app.identifier.toLowerCase().includes(query),
      )
  }, [added, search, state])

  const submit = async (input: AddAppInput) => {
    if (busy) return
    setBusy(true)
    setError(null)
    try {
      const next = await addApp(input)
      onAdded(next)
      onClose()
    } catch (caught) {
      setError(messageOf(caught))
    } finally {
      setBusy(false)
    }
  }

  const addRunning = (app: RunningApp) => {
    void submit({
      identifier: app.identifier,
      name: app.name,
      initial: app.initial,
      color: app.color,
    })
  }

  const addIdentifier = () => {
    if (!identifier.trim()) {
      setError('Enter an identifier first.')
      return
    }
    void submit({ identifier })
  }

  return (
    <AccessibleDialog
      title="Add an application"
      description="Pick a running app, or enter an identifier. Identifiers are case-sensitive."
      eyebrow="Apps"
      onClose={onClose}
      testId="add-app-dialog"
      closeLabel="Close add application"
      footer={
        <>
          <span className="mr-auto font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {state.apps.length} of {state.maxApps} app levels used
          </span>
          <Button type="button" variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form="add-app-form" disabled={busy || full || !identifier.trim()}>
            {busy ? 'Adding…' : 'Add'}
          </Button>
        </>
      }
    >
      <div>
        <label htmlFor={`${titleId}-search`} className="nf-eyebrow">
          Running now
        </label>
        <div className="relative mt-1.5">
          <Search
            className="pointer-events-none absolute left-2.5 top-2 h-4 w-4 text-[var(--nf-color-text-tertiary)]"
            aria-hidden="true"
          />
          <Input
            id={`${titleId}-search`}
            data-autofocus
            className="pl-8"
            placeholder="Search running apps"
            aria-label="Search running apps"
            value={search}
            disabled={full}
            onChange={(event) => setSearch(event.target.value)}
          />
        </div>

        <ul className="mt-2 max-h-56 space-y-1 overflow-y-auto" aria-label="Running applications">
          {running.length === 0 ? (
            <li className="rounded-field border border-dashed border-[var(--nf-color-border-default)] px-3 py-4 text-center text-[11px] text-[var(--nf-color-text-secondary)]">
              {full
                ? atLimitReason
                : 'No apps are playing audio right now. Start playback, or enter an identifier below.'}
            </li>
          ) : (
            running.map((app) => (
              <li key={app.identifier}>
                <button
                  type="button"
                  disabled={busy || full}
                  onClick={() => addRunning(app)}
                  className={cn(
                    'flex w-full items-center gap-2.5 rounded-field border border-[var(--nf-color-border-subtle)] px-2.5 py-2 text-left transition-colors',
                    'hover:bg-[var(--nf-color-action-ghost-bg-hover)] disabled:opacity-45',
                  )}
                >
                  <span
                    className="flex h-6 w-6 shrink-0 items-center justify-center rounded-badge text-[10px] font-semibold text-white"
                    style={{ background: app.color }}
                    aria-hidden="true"
                  >
                    {app.initial}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-[11px] font-medium">{app.name}</span>
                    <span className="block truncate font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                      {app.identifier}
                    </span>
                  </span>
                  <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                </button>
              </li>
            ))
          )}
        </ul>
      </div>

      <form
        id="add-app-form"
        className="mt-4 border-t border-[var(--nf-color-border-subtle)] pt-4"
        onSubmit={(event) => {
          event.preventDefault()
          addIdentifier()
        }}
      >
        <label htmlFor={`${titleId}-identifier`} className="nf-eyebrow">
          Or enter an identifier
        </label>
        <div className="mt-1.5 flex gap-2">
          <Input
            id={`${titleId}-identifier`}
            placeholder="com.vendor.app"
            aria-label="Application identifier"
            autoComplete="off"
            value={identifier}
            disabled={full}
            onChange={(event) => {
              setIdentifier(event.target.value)
              setError(null)
            }}
          />
          <Button
            type="submit"
            variant="secondary"
            disabled={busy || full}
            aria-label="Add identifier"
          >
            Add ID
          </Button>
        </div>
        <p className="mt-1.5 font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Unknown IDs save as “Waiting for this app”. Already-added apps are hidden.
        </p>
        {error && (
          <p
            role="alert"
            className="mt-2 rounded-field bg-[var(--nf-color-feedback-danger-surface)] px-2.5 py-1.5 text-[10px] text-[var(--nf-color-feedback-danger)]"
          >
            {error}
          </p>
        )}
      </form>
    </AccessibleDialog>
  )
}
