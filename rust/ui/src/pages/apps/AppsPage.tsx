import { CircleAlert, Info, Plus, Volume2, X } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { AddAppDialog } from '@/components/apps/AddAppDialog'
import { AppIcon } from '@/components/apps/AppIcon'
import { AppLevelRow } from '@/components/apps/AppLevelRow'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { DuckingControls } from '@/components/apps/DuckingControls'
import { ExclusionsPanel } from '@/components/apps/ExclusionsPanel'
import { MockPlatformSwitch } from '@/components/apps/MockPlatformSwitch'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
import { subscribeConfigChanges } from '@/lib/configApi'
import { isTauri } from '@/lib/api'
import {
  getAppsActivity,
  getAppsState,
  hideApp,
  pinApp,
  removeApp,
  setAppLevel,
  setAppMuted,
  setDuckLevel,
  setDuckingEnabled,
  subscribeAppsChanges,
  unhideApp,
  unpinApp,
  type AppLevel,
  type AppsState,
} from '@/lib/appsApi'
import {
  perAppCaptureSummary,
  perAppNote,
  resolvePlatform,
  supportsExclusions,
} from '@/lib/platform'

type AppsView = 'levels' | 'exclusions'

const STEPPED_ASIDE_REASON =
  'App controls are paused while Neutrafi is out of the audio path. Turn Correction on to use them.'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function AppsPage() {
  const [state, setState] = useState<AppsState | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [loading, setLoading] = useState(true)
  const [view, setView] = useState<AppsView>('levels')
  const [addOpen, setAddOpen] = useState(false)
  const [pickerError, setPickerError] = useState<string | null>(null)
  const [hiddenOpen, setHiddenOpen] = useState(false)
  const [pendingRemove, setPendingRemove] = useState<AppLevel | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [liveActivity, setLiveActivity] = useState<Record<string, number>>({})
  const activityMeter = state?.capabilities?.activityMeter === true
  const platform = state?.platform ?? resolvePlatform()
  const platformNote = perAppNote(platform)

  const refresh = useCallback(async () => {
    try {
      setState(await getAppsState())
      setError(null)
    } catch (caught) {
      setError(messageOf(caught))
    }
  }, [])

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

  useEffect(() => {
    let cancelled = false
    const offs: Array<() => void> = []
    void subscribeConfigChanges(() => {
      if (!cancelled) void refresh()
    }).then((off) => {
      if (cancelled) off()
      else offs.push(off)
    })
    void subscribeAppsChanges(() => {
      if (!cancelled) void refresh()
    }).then((off) => {
      if (cancelled) off()
      else offs.push(off)
    })
    return () => {
      cancelled = true
      for (const off of offs) off()
    }
  }, [refresh])

  useEffect(() => {
    let timer: number | undefined
    const stop = () => {
      if (timer !== undefined) {
        window.clearInterval(timer)
        timer = undefined
      }
    }
    const start = () => {
      if (timer === undefined && document.visibilityState === 'visible') {
        timer = window.setInterval(() => {
          void refresh()
        }, 2000)
      }
    }
    const onVisibility = () => {
      if (document.visibilityState === 'visible') start()
      else stop()
    }
    start()
    document.addEventListener('visibilitychange', onVisibility)
    return () => {
      stop()
      document.removeEventListener('visibilitychange', onVisibility)
    }
  }, [refresh])

  useEffect(() => {
    if (!isTauri || !activityMeter) return
    let cancelled = false
    let reading = false
    const poll = () => {
      if (reading || document.visibilityState !== 'visible') return
      reading = true
      void getAppsActivity()
        .then((rows) => {
          if (cancelled) return
          setLiveActivity(
            Object.fromEntries(rows.map((row) => [row.identifier.toLowerCase(), row.activity])),
          )
        })
        .catch(() => {})
        .finally(() => {
          reading = false
        })
    }
    poll()
    const timer = window.setInterval(poll, 100)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [activityMeter])

  const update = (next: AppsState) => setState(next)
  // The picker lists apps playing right now, so fetch a fresh list on open.
  const openAdd = () => {
    setAddOpen(true)
    setPickerError(null)
    getAppsState().then(setState, (caught: unknown) => setPickerError(messageOf(caught)))
  }

  const run = async (action: () => Promise<AppsState>) => {
    try {
      update(await action())
    } catch (caught) {
      setNotice(messageOf(caught))
    }
  }

  const togglePin = (app: AppLevel) => {
    void run(() => (app.pinned ? unpinApp(app.id) : pinApp(app.id, app.name)))
  }

  const confirmRemove = async () => {
    if (!pendingRemove) return
    try {
      update(await removeApp(pendingRemove.id))
      setNotice(`${pendingRemove.name} returns to 100 percent.`)
      setPendingRemove(null)
    } catch (caught) {
      setNotice(messageOf(caught))
    }
  }

  const permissionDenied = state?.permission === 'denied'
  const processingOff = state ? !state.processingEnabled : false
  const capability = state?.capabilities
  const maxLevel = capability?.maxLevel ?? 100
  const perAppUnsupported = capability ? !capability.perAppVolume : false
  const duckingUnsupported = capability ? !capability.ducking : false
  const steppedAside = state?.steppedAside === true
  const levelsDisabled = permissionDenied || processingOff || perAppUnsupported || steppedAside
  const disabledReason = permissionDenied
    ? 'Per-app levels are paused until System Audio Recording is allowed.'
    : steppedAside
      ? STEPPED_ASIDE_REASON
      : processingOff
        ? 'Correction is off. Saved levels apply when you turn it on.'
        : perAppUnsupported
          ? (capability?.detail ??
            'Per-app gain is not available in this build. Apps are listed read-only.')
          : null

  return (
    <div className="nf-page">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Apps</h1>
          <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            Turn one app down{maxLevel > 100 ? ', up' : ''} or mute it without touching the master.
            {maxLevel > 100 ? ' A level can lower an app or boost it above 100 percent.' : ''} Apps
            you exclude skip Correction.
          </p>
        </div>
        <div className="nf-segmented nf-segmented-md mt-1" role="group" aria-label="Apps view">
          <button
            type="button"
            className="nf-segment"
            aria-pressed={view === 'levels'}
            onClick={() => setView('levels')}
          >
            Levels
          </button>
          <button
            type="button"
            className="nf-segment"
            aria-pressed={view === 'exclusions'}
            onClick={() => setView('exclusions')}
          >
            Exclusions
          </button>
        </div>
      </div>

      {notice && (
        <div role="status" aria-live="polite" className="nf-note mt-3 items-center">
          <Info aria-hidden="true" />
          <span className="flex-1">{notice}</span>
          <button
            type="button"
            className="flex items-center gap-1 rounded-full px-2 py-0.5 text-[11.5px] font-medium text-[var(--nf-color-text-secondary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-foreground"
            onClick={() => setNotice(null)}
          >
            <X className="h-3 w-3" aria-hidden="true" />
            Dismiss
          </button>
        </div>
      )}

      {steppedAside && (
        <PlatformNote tone="warning" className="mt-3">
          {STEPPED_ASIDE_REASON}
        </PlatformNote>
      )}

      {permissionDenied && (
        <PlatformNote tone="warning" title="System Audio Recording is off" className="mt-3">
          Per-app levels need the system-audio permission. Everything still plays through the
          master, and saved levels apply when access returns. Permission settings live in Settings ›
          Permissions.
        </PlatformNote>
      )}

      {error && (
        <div role="alert" className="nf-note mt-3 flex-wrap items-center" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          <span className="min-w-0 flex-1 text-[var(--nf-color-text-primary)]">{error}</span>
          <Button type="button" variant="secondary" size="sm" onClick={() => void load()}>
            Retry
          </Button>
        </div>
      )}

      {view === 'exclusions' && state ? (
        <ExclusionsPanel state={state} onState={update} onToast={setNotice} />
      ) : (
        <>
          <section className="nf-card mt-5 p-5" aria-label="Ducking">
            {state ? (
              <DuckingControls
                state={state}
                disabled={levelsDisabled || duckingUnsupported}
                onDuckingChange={(enabled) => void run(() => setDuckingEnabled(enabled))}
                onDuckLevelChange={(level) => void run(() => setDuckLevel(level))}
              />
            ) : (
              <div className="flex h-[72px] items-center gap-3">
                <span className="h-4 w-9 animate-pulse rounded-full bg-[var(--nf-color-surface-sunken)]" />
                <span className="h-3 w-36 animate-pulse rounded bg-[var(--nf-color-surface-sunken)]" />
                <span className="h-1.5 w-40 animate-pulse rounded-full bg-[var(--nf-color-surface-sunken)]" />
              </div>
            )}
          </section>

          <section className="mt-4" aria-labelledby="apps-levels-title">
            <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2 px-1">
              <div className="flex items-baseline gap-2.5">
                <h2 id="apps-levels-title" className="text-[15px] font-semibold">
                  App levels
                </h2>
                <span className="nf-meta">
                  {state
                    ? state.apps.length === 1
                      ? '1 app'
                      : `${state.apps.length} apps`
                    : 'Loading…'}
                </span>
                {state && (state.hiddenApps?.length ?? 0) > 0 && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={() => setHiddenOpen(true)}
                  >
                    {state.hiddenApps.length} hidden
                  </Button>
                )}
              </div>
              <Button
                type="button"
                size="sm"
                onClick={openAdd}
                disabled={permissionDenied || loading || steppedAside}
                title={
                  permissionDenied
                    ? 'Allow System Audio Recording first'
                    : steppedAside
                      ? STEPPED_ASIDE_REASON
                      : undefined
                }
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                Add app
              </Button>
            </div>

            {loading && !state ? (
              <div className="nf-card divide-y divide-[var(--nf-ink-line)] !p-0" aria-busy="true">
                {[0, 1, 2].map((row) => (
                  <div key={row} className="flex items-center gap-3 px-5 py-4">
                    <span className="h-10 w-10 animate-pulse rounded-chip bg-[var(--nf-color-surface-sunken)]" />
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
                title="No apps in the list"
                body="Nothing is playing or pinned. Add an app when one needs its own level or mute."
                icon={<Volume2 className="h-5 w-5" aria-hidden="true" />}
                action={
                  <Button
                    type="button"
                    size="sm"
                    disabled={permissionDenied || steppedAside}
                    onClick={openAdd}
                  >
                    <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                    Add app
                  </Button>
                }
              />
            ) : state ? (
              <ul
                aria-label="Applications with their own level"
                className="nf-card divide-y divide-[var(--nf-ink-line)] !p-0"
              >
                {state.apps.map((app) => (
                  <AppLevelRow
                    key={app.id}
                    app={{
                      ...app,
                      activity: liveActivity[app.identifier.toLowerCase()] ?? app.activity,
                    }}
                    disabled={levelsDisabled || (capability?.systemMixer === true && !app.playing)}
                    disabledReason={levelsDisabled ? disabledReason : null}
                    supportsExclusions={supportsExclusions(state.platform)}
                    showActivity={
                      isTauri
                        ? app.identifier.toLowerCase() in liveActivity
                        : (state.capabilities?.activityMeter ?? true)
                    }
                    maxLevel={maxLevel}
                    onLevelChange={(level) => run(() => setAppLevel(app.id, level))}
                    onMutedChange={(muted) => void run(() => setAppMuted(app.id, muted))}
                    onTogglePin={() => togglePin(app)}
                    onHide={() => void run(() => hideApp(app.id))}
                    onRemove={() => setPendingRemove(app)}
                    onOpenExclusions={() => setView('exclusions')}
                  />
                ))}
              </ul>
            ) : null}
          </section>

          <div className="mt-3 grid gap-2">
            {platformNote && <PlatformNote tone="warning">{platformNote}</PlatformNote>}
            {perAppUnsupported && (
              <PlatformNote tone="warning" title="Per-app control is read-only here">
                {capability?.detail ??
                  'The current build lists apps that produce audio, but its tap cannot apply per-app gain or mute. Levels stay saved and disabled.'}
              </PlatformNote>
            )}
            {duckingUnsupported && (
              <PlatformNote title="Auto-ducking is not available">
                {capability?.systemMixer
                  ? 'Ducking needs per-app peaks. The system mixer does not expose them, so the control is disabled instead of pretending to lower other apps.'
                  : 'Ducking needs per-app peaks. The current tap does not expose them, so the control is disabled instead of pretending to lower other apps.'}
              </PlatformNote>
            )}
            <p className="nf-meta px-1">{perAppCaptureSummary(platform)}</p>
          </div>
        </>
      )}

      <MockPlatformSwitch platform={platform} />

      {addOpen && state && (
        <AddAppDialog
          state={state}
          loadError={pickerError}
          onClose={() => setAddOpen(false)}
          onAdded={(next) => {
            update(next)
            setNotice('App pinned to the list. Its level applies when it plays.')
          }}
        />
      )}

      {hiddenOpen && state && (
        <AccessibleDialog
          title="Hidden apps"
          description="Hidden apps stay out of the list. Their saved levels still apply; Show again returns them when they play or are saved."
          eyebrow="Apps"
          onClose={() => setHiddenOpen(false)}
          testId="hidden-apps-dialog"
          closeLabel="Close hidden apps"
        >
          {(state.hiddenApps ?? []).length === 0 ? (
            <p className="nf-meta">No hidden apps.</p>
          ) : (
            <ul className="space-y-1.5" aria-label="Hidden applications">
              {(state.hiddenApps ?? []).map((app) => (
                <li key={app.id}>
                  <div className="nf-well flex items-center gap-3 px-3.5 py-3">
                    <div className="min-w-0 flex-1">
                      <p className="text-[14px] font-semibold">{app.name}</p>
                      <p className="truncate text-[11.5px] text-[var(--nf-color-text-tertiary)]">
                        {app.identifier}
                      </p>
                    </div>
                    <Button
                      type="button"
                      variant="secondary"
                      size="sm"
                      onClick={() => void run(() => unhideApp(app.id))}
                    >
                      Show again
                    </Button>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </AccessibleDialog>
      )}

      {pendingRemove && (
        <AccessibleDialog
          title={`Remove “${pendingRemove.name}” level?`}
          description="The app returns to 100 percent. It stays in the list while it plays or is pinned."
          eyebrow="Apps"
          onClose={() => setPendingRemove(null)}
          testId="remove-app-dialog"
          closeLabel="Close remove app"
          footer={
            <>
              <Button type="button" variant="secondary" onClick={() => setPendingRemove(null)}>
                Cancel
              </Button>
              <Button type="button" variant="destructive" onClick={() => void confirmRemove()}>
                Remove
              </Button>
            </>
          }
        >
          <div className="nf-well flex items-center gap-3 px-3.5 py-3">
            <AppIcon
              identifier={pendingRemove.identifier}
              name={pendingRemove.name}
              color={pendingRemove.color}
              initial={pendingRemove.initial}
              className="h-9 w-9 text-[14px]"
            />
            <div className="min-w-0">
              <p className="text-[14px] font-semibold">{pendingRemove.name}</p>
              <p className="truncate text-[11.5px] text-[var(--nf-color-text-tertiary)]">
                {pendingRemove.identifier}
              </p>
            </div>
          </div>
        </AccessibleDialog>
      )}
    </div>
  )
}
