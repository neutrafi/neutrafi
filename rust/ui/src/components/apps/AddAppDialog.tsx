import { CircleAlert, Plus, Search } from 'lucide-react'
import { useId, useMemo, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { AppIcon } from '@/components/apps/AppIcon'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  addApp,
  runningAppsFor,
  type AddAppInput,
  type AppsState,
  type RunningApp,
} from '@/lib/appsApi'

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
          <span className="nf-meta mr-auto">
            {state.apps.length} of {state.maxApps} app levels used
          </span>
          <Button type="button" variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form="add-app-form" disabled={busy || full || !identifier.trim()}>
            {busy ? 'Adding…' : 'Add'}
          </Button>
        </>
      }
    >
      <div>
        <label htmlFor={`${titleId}-search`} className="nf-group-label">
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

        <ul
          className="mt-2.5 max-h-60 space-y-1.5 overflow-y-auto"
          aria-label="Running applications"
        >
          {running.length === 0 ? (
            <li className="nf-well px-4 py-5 text-center text-[12.5px] text-[var(--nf-color-text-secondary)]">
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
                  className="nf-well flex w-full items-center gap-3 px-3 py-2.5 text-left disabled:opacity-45"
                >
                  <AppIcon
                    identifier={app.identifier}
                    name={app.name}
                    color={app.color}
                    initial={app.initial}
                    className="h-8 w-8 text-[13px]"
                  />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-[13px] font-semibold">{app.name}</span>
                    <span className="block truncate text-[11.5px] text-[var(--nf-color-text-tertiary)]">
                      {app.identifier}
                    </span>
                  </span>
                  <Plus
                    className="h-4 w-4 text-[var(--nf-color-text-secondary)]"
                    aria-hidden="true"
                  />
                </button>
              </li>
            ))
          )}
        </ul>
      </div>

      <form
        id="add-app-form"
        className="mt-5 border-t border-[var(--nf-ink-line)] pt-4"
        onSubmit={(event) => {
          event.preventDefault()
          addIdentifier()
        }}
      >
        <label htmlFor={`${titleId}-identifier`} className="nf-group-label">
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
        <p className="nf-meta mt-2 leading-4">
          Unknown IDs save as “Waiting for this app”. Already-added apps are hidden.
        </p>
        {error && (
          <p role="alert" className="nf-note mt-3" data-tone="danger">
            <CircleAlert aria-hidden="true" />
            {error}
          </p>
        )}
      </form>
    </AccessibleDialog>
  )
}
