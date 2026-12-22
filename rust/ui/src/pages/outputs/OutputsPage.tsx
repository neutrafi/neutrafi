import { Cable, CircleAlert, FlaskConical, Info, RefreshCw, Volume2, X } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { MockPlatformSwitch } from '@/components/apps/MockPlatformSwitch'
import { EffectSetupNotice } from '@/components/EffectSetupNotice'
import { OutputSoundLine } from '@/components/outputs/OutputSoundLine'
import { Button } from '@/components/ui/button'
import { useEqLibrary } from '@/hooks/useEqLibrary'
import { DevicesView } from '@/pages/outputs/DevicesView'
import { GroupsView } from '@/pages/outputs/GroupsView'
import { RoutesView } from '@/pages/outputs/RoutesView'
import {
  getOutputsState,
  startDeviceWatch,
  subscribeDeviceChanges,
  type AudioDevice,
  type OutputsState,
} from '@/lib/outputsApi'
import { resolvePlatform } from '@/lib/platform'
import { subscribeConfigChanges } from '@/lib/configApi'
import { subscribeVolumeChanges, type VolumeChange } from '@/lib/volumeApi'
import type { ProfileSummary } from '@/types'

type OutputsView = 'devices' | 'routes' | 'groups'

const VIEWS: ReadonlyArray<{
  id: OutputsView
  label: string
  icon: typeof Volume2
}> = [
  { id: 'devices', label: 'Devices', icon: Volume2 },
  { id: 'routes', label: 'Routes & Compare', icon: Cable },
  { id: 'groups', label: 'Groups', icon: FlaskConical },
]

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** A row shows the device's own volume and mute, never Neutrafi's software ones. */
function withOwnVolume(device: AudioDevice, change: VolumeChange): AudioDevice {
  return {
    ...device,
    volumeLevel: change.path === 'software' ? device.volumeLevel : change.level,
    muted: device.muteWritable ? change.muted : device.muted,
  }
}

export function OutputsPage({ profiles = [] }: { profiles?: ReadonlyArray<ProfileSummary> }) {
  const [state, setState] = useState<OutputsState | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [view, setView] = useState<OutputsView>('devices')
  const [notice, setNotice] = useState<string | null>(null)
  const library = useEqLibrary()
  const platform = state?.platform ?? resolvePlatform()
  const sound = (id: string) => (
    <OutputSoundLine id={id} profiles={profiles} library={library} onNotice={setNotice} />
  )

  /** Resolves to false when the outputs could not be read; `error` says why. */
  const load = useCallback(async () => {
    setLoading(true)
    setError(null)
    try {
      setState(await getOutputsState())
      return true
    } catch (caught) {
      setError(messageOf(caught))
      return false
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

  /** Refresh without replacing the page with the loading skeleton. */
  const refresh = useCallback(async () => {
    try {
      setState(await getOutputsState())
      setError(null)
    } catch (caught) {
      setError(messageOf(caught))
    }
  }, [])

  useEffect(() => {
    let cancelled = false
    let unlisten: () => void = () => {}
    let unlistenConfig: () => void = () => {}
    void (async () => {
      await startDeviceWatch()
      const stop = await subscribeDeviceChanges(() => {
        if (!cancelled) void refresh()
      })
      if (cancelled) stop()
      else unlisten = stop
      const stopConfig = await subscribeConfigChanges(() => {
        if (!cancelled) void refresh()
      })
      if (cancelled) stopConfig()
      else unlistenConfig = stopConfig
    })()
    return () => {
      cancelled = true
      unlisten()
      unlistenConfig()
    }
  }, [refresh])

  useEffect(() => {
    let cancelled = false
    let unlisten: () => void = () => {}
    void subscribeVolumeChanges((change) => {
      const id = change.deviceId
      if (!id) return
      setState((current) =>
        current
          ? {
              ...current,
              devices: current.devices.map((entry) =>
                entry.id === id ? withOwnVolume(entry, change) : entry,
              ),
            }
          : current,
      )
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten()
    }
  }, [])

  return (
    <div className="nf-page">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Outputs</h1>
          <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            Choose where you listen. Each output keeps its own correction, target and EQ.
          </p>
        </div>
        <div
          className="nf-segmented nf-segmented-md mt-1"
          role="group"
          aria-label="Outputs sections"
        >
          {VIEWS.map((entry) => {
            const Icon = entry.icon
            return (
              <button
                key={entry.id}
                type="button"
                className="nf-segment inline-flex items-center gap-1.5"
                aria-pressed={view === entry.id}
                onClick={() => setView(entry.id)}
              >
                <Icon className="h-3.5 w-3.5" aria-hidden="true" />
                {entry.label}
              </button>
            )
          })}
        </div>
      </div>

      <EffectSetupNotice />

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

      {error && (
        <div role="alert" className="nf-note mt-3 flex-wrap items-center" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          <span className="min-w-0 flex-1 text-[var(--nf-color-text-primary)]">{error}</span>
          <Button type="button" variant="secondary" size="sm" onClick={() => void load()}>
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            Retry
          </Button>
        </div>
      )}

      {loading && !state ? (
        <div className="nf-card mt-5 divide-y divide-[var(--nf-ink-line)] !p-0" aria-busy="true">
          {[0, 1, 2, 3].map((row) => (
            <div key={row} className="flex items-center gap-3 px-5 py-4">
              <span className="h-9 w-9 animate-pulse rounded-full bg-[var(--nf-color-surface-sunken)]" />
              <div className="flex-1 space-y-1.5">
                <span className="block h-3 w-40 animate-pulse rounded bg-[var(--nf-color-surface-sunken)]" />
                <span className="block h-2 w-64 animate-pulse rounded bg-[var(--nf-color-surface-sunken)]" />
              </div>
              <span className="h-7 w-28 animate-pulse rounded-full bg-[var(--nf-color-surface-sunken)]" />
            </div>
          ))}
          <span className="sr-only">Loading audio devices</span>
        </div>
      ) : state ? (
        <>
          {view === 'devices' && (
            <DevicesView
              state={state}
              sound={sound}
              onState={setState}
              onNotice={setNotice}
              onReload={load}
            />
          )}
          {view === 'routes' && (
            <RoutesView state={state} onState={setState} onNotice={setNotice} />
          )}
          {view === 'groups' && (
            <GroupsView
              state={state}
              sound={sound}
              onState={setState}
              onNotice={setNotice}
              onReload={load}
            />
          )}
        </>
      ) : null}

      <MockPlatformSwitch platform={platform} />
    </div>
  )
}
