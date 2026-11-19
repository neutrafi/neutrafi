import { Plus, ShieldOff, Volume2 } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { AddAppDialog } from '@/components/apps/AddAppDialog'
import { AppLevelRow } from '@/components/apps/AppLevelRow'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { DuckingControls } from '@/components/apps/DuckingControls'
import { ExclusionsPanel } from '@/components/apps/ExclusionsPanel'
import { MockPlatformSwitch } from '@/components/apps/MockPlatformSwitch'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
import {
  getAppsState,
  removeApp,
  setAppLevel,
  setAppMuted,
  setDuckLevel,
  setDuckingEnabled,
  type AppLevel,
  type AppsState,
} from '@/lib/appsApi'
import { perAppCaptureMode, perAppNote, resolvePlatform, supportsExclusions } from '@/lib/platform'

type AppsView = 'levels' | 'exclusions'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function AppsPage() {
  const [state, setState] = useState<AppsState | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [loading, setLoading] = useState(true)
  const [view, setView] = useState<AppsView>('levels')
  const [addOpen, setAddOpen] = useState(false)
  const [pendingRemove, setPendingRemove] = useState<AppLevel | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const platform = state?.platform ?? resolvePlatform()
  const platformNote = perAppNote(platform)

  const load = useCallback(async () => {
    setLoading(true)
    setError(null)
    try {
      setState(await getAppsState())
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

  const update = (next: AppsState) => setState(next)

  const run = async (action: () => Promise<AppsState>) => {
    try {
      update(await action())
    } catch (caught) {
      setNotice(messageOf(caught))
    }
  }

  const confirmRemove = async () => {
    if (!pendingRemove) return
    try {
      update(await removeApp(pendingRemove.id))
      setNotice(`${pendingRemove.name} returns to the main mix immediately.`)
      setPendingRemove(null)
    } catch (caught) {
      setNotice(messageOf(caught))
    }
  }

  const permissionDenied = state?.permission === 'denied'
  const processingOff = state ? !state.processingEnabled : false
  const capability = state?.capabilities
  const perAppUnsupported = capability ? !capability.perAppVolume : false
  const duckingUnsupported = capability ? !capability.ducking : false
  const levelsDisabled = permissionDenied || processingOff || perAppUnsupported
  const disabledReason = permissionDenied
    ? 'Per-app levels are paused until System Audio Recording is allowed.'
    : processingOff
      ? 'Processing is off. Saved levels apply when you turn it on.'
      : perAppUnsupported
        ? (capability?.detail ??
          'Per-app gain is not available in this build. Apps are listed read-only.')
        : null
  const atCap = state ? state.apps.length >= state.maxApps : false

  return (
    <div className="nf-page">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Apps</h1>
          <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            Give one app its own attenuation or mute without touching the master. Excluded apps keep
            their original output path.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {view === 'exclusions' ? (
            <Button type="button" variant="secondary" size="sm" onClick={() => setView('levels')}>
              Back to levels
            </Button>
          ) : (
            <>
              <Button
                type="button"
                size="sm"
                onClick={() => setAddOpen(true)}
                disabled={permissionDenied || atCap || loading}
                title={
                  atCap
                    ? `Up to ${state?.maxApps ?? 8} apps`
                    : permissionDenied
                      ? 'Allow System Audio Recording first'
                      : undefined
                }
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                Add app
              </Button>
              <Button
                type="button"
                variant="secondary"
                size="sm"
                onClick={() => setView('exclusions')}
              >
                <ShieldOff className="h-3.5 w-3.5" aria-hidden="true" />
                Exclusions
              </Button>
            </>
          )}
        </div>
      </div>

      {notice && (
        <div
          role="status"
          aria-live="polite"
          className="mt-3 flex items-center gap-2 rounded-field border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-overlay)] px-3 py-2 text-[10px] text-[var(--nf-color-text-secondary)]"
        >
          <Volume2 className="h-3.5 w-3.5 shrink-0 text-[var(--accent)]" aria-hidden="true" />
          <span className="flex-1">{notice}</span>
          <button
            type="button"
            className="font-mono text-[9px] text-[var(--nf-color-text-tertiary)] hover:text-foreground"
            onClick={() => setNotice(null)}
          >
            Dismiss
          </button>
        </div>
      )}

      {permissionDenied && (
        <PlatformNote tone="warning" title="System Audio Recording is off" className="mt-3">
          Per-app levels need the system-audio permission. Everything still plays through the
          master, and saved levels apply when access returns. Permission settings live in Settings ›
          Permissions.
        </PlatformNote>
      )}

      {error && (
        <div
          role="alert"
          className="mt-3 flex flex-wrap items-center gap-2 rounded-field border border-[var(--nf-color-border-default)] bg-[var(--nf-color-feedback-danger-surface)] px-3 py-2 text-[10px] text-[var(--nf-color-feedback-danger)]"
        >
          <span className="min-w-0 flex-1">{error}</span>
          <Button type="button" variant="secondary" size="sm" onClick={() => void load()}>
            Retry
          </Button>
        </div>
      )}

      {view === 'exclusions' && state ? (
        <ExclusionsPanel state={state} onState={update} onToast={setNotice} />
      ) : (
        <>
          <section className="nf-card mt-4 p-3" aria-label="Ducking">
            {state ? (
              <DuckingControls
                state={state}
                disabled={levelsDisabled || duckingUnsupported}
                onDuckingChange={(enabled) => void run(() => setDuckingEnabled(enabled))}
                onDuckLevelChange={(level) => void run(() => setDuckLevel(level))}
              />
            ) : (
              <div className="flex h-10 items-center gap-3">
                <span className="h-4 w-9 animate-pulse rounded-full bg-[var(--nf-color-surface-sunken)]" />
                <span className="h-3 w-36 animate-pulse rounded bg-[var(--nf-color-surface-sunken)]" />
                <span className="h-1.5 w-40 animate-pulse rounded-full bg-[var(--nf-color-surface-sunken)]" />
              </div>
            )}
          </section>

          <section className="mt-3" aria-labelledby="apps-levels-title">
            <div className="mb-1.5 flex items-baseline justify-between gap-2 px-1">
              <h2 id="apps-levels-title" className="text-[12px] font-semibold">
                App levels
              </h2>
              <span className="font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
                {state ? `${state.apps.length} of ${state.maxApps} app levels` : 'Loading…'}
              </span>
            </div>

            {loading && !state ? (
              <div
                className="nf-card divide-y divide-[var(--nf-color-border-subtle)]"
                aria-busy="true"
              >
                {[0, 1, 2].map((row) => (
                  <div key={row} className="flex items-center gap-3 px-3 py-4">
                    <span className="h-7 w-7 animate-pulse rounded-field bg-[var(--nf-color-surface-sunken)]" />
                    <div className="flex-1 space-y-1.5">
                      <span className="block h-3 w-32 animate-pulse rounded bg-[var(--nf-color-surface-sunken)]" />
                      <span className="block h-2 w-48 animate-pulse rounded bg-[var(--nf-color-surface-sunken)]" />
                    </div>
                    <span className="h-1.5 w-24 animate-pulse rounded-full bg-[var(--nf-color-surface-sunken)]" />
                    <span className="h-1.5 w-32 animate-pulse rounded-full bg-[var(--nf-color-surface-sunken)]" />
                  </div>
                ))}
                <span className="sr-only">Loading app levels</span>
              </div>
            ) : state && state.apps.length === 0 ? (
              <EmptyState
                title="No apps have their own level"
                body="Everything plays through the master. Add an app when one needs its own level or mute."
                icon={<Volume2 className="h-5 w-5" aria-hidden="true" />}
                action={
                  <Button
                    type="button"
                    size="sm"
                    disabled={permissionDenied}
                    onClick={() => setAddOpen(true)}
                  >
                    <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                    Add app
                  </Button>
                }
              />
            ) : state ? (
              <ul
                aria-label="Applications with their own level"
                className="nf-card divide-y divide-[var(--nf-color-border-subtle)]"
              >
                {state.apps.map((app) => (
                  <AppLevelRow
                    key={app.id}
                    app={app}
                    disabled={levelsDisabled}
                    disabledReason={disabledReason}
                    supportsExclusions={supportsExclusions(state.platform)}
                    onLevelChange={(level) => void run(() => setAppLevel(app.id, level))}
                    onMutedChange={(muted) => void run(() => setAppMuted(app.id, muted))}
                    onRemove={() => setPendingRemove(app)}
                    onOpenExclusions={() => setView('exclusions')}
                  />
                ))}
              </ul>
            ) : null}
          </section>

          <div className="mt-3 grid gap-2">
            <PlatformNote title="Attenuation only">
              An app’s level only ever reduces its signal (0–100%). Apps that are not playing keep
              their saved level and apply it when they next play. Excluded apps keep their own path.
            </PlatformNote>
            {platformNote && <PlatformNote tone="warning">{platformNote}</PlatformNote>}
            {perAppUnsupported && (
              <PlatformNote tone="warning" title="Per-app control is read-only here">
                {capability?.detail ??
                  'The current build lists apps that produce audio, but its tap cannot apply per-app gain or mute. Levels stay saved and disabled.'}
              </PlatformNote>
            )}
            {duckingUnsupported && (
              <PlatformNote title="Auto-ducking is not available">
                Ducking needs per-app peaks. The current tap does not expose them, so the control is
                disabled instead of pretending to lower other apps.
              </PlatformNote>
            )}
            <p className="font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
              Capture mode: {perAppCaptureMode(platform)}
              {state ? ` · ${state.apps.length} of ${state.maxApps} app levels` : ''}
            </p>
          </div>
        </>
      )}

      <MockPlatformSwitch platform={platform} />

      {addOpen && state && (
        <AddAppDialog
          state={state}
          onClose={() => setAddOpen(false)}
          onAdded={(next) => {
            update(next)
            setNotice('App added. Its saved level applies when it plays.')
          }}
        />
      )}

      {pendingRemove && (
        <AccessibleDialog
          title={`Remove “${pendingRemove.name}” level?`}
          description="The app returns to the main mix immediately and its saved level is forgotten."
          eyebrow="Apps"
          onClose={() => setPendingRemove(null)}
          testId="remove-app-dialog"
          closeLabel="Close remove app"
          footer={
            <>
              <Button type="button" variant="ghost" onClick={() => setPendingRemove(null)}>
                Cancel
              </Button>
              <Button type="button" variant="destructive" onClick={() => void confirmRemove()}>
                Remove
              </Button>
            </>
          }
        >
          <div className="flex items-center gap-2 rounded-field bg-[var(--nf-color-surface-sunken)] px-3 py-2">
            <span
              className="flex h-7 w-7 items-center justify-center rounded-field text-[11px] font-semibold text-white"
              style={{ background: pendingRemove.color }}
              aria-hidden="true"
            >
              {pendingRemove.initial}
            </span>
            <div className="min-w-0">
              <p className="text-[11px] font-medium">{pendingRemove.name}</p>
              <p className="truncate font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
                {pendingRemove.identifier}
              </p>
            </div>
          </div>
        </AccessibleDialog>
      )}
    </div>
  )
}
