import { RefreshCw, Unplug } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { DeviceRow } from '@/components/outputs/DeviceRow'
import { DeviceLostDialog } from '@/components/outputs/OutputDialogs'
import { PriorityList } from '@/components/outputs/PriorityList'
import { FormatChangeDialog, rateOptions } from '@/components/outputs/FormatChangeDialog'
import { SignalPathCard } from '@/pages/outputs/SignalPathCard'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { useOutputView } from '@/hooks/useOutputView'
import {
  changeSampleRate,
  playingGroup,
  routeInUse,
  selectOutput,
  setDeviceMute,
  setDeviceVolume,
  setFallback,
  setFollowSystemOutput,
  setPriority,
  setReturnWhenReappears,
  SYSTEM_DEFAULT,
  type AudioDevice,
  type FallbackPolicy,
  type OutputGroup,
  type OutputsState,
} from '@/lib/outputsApi'
import { sampleRateNote, supportsSampleRateChange } from '@/lib/platform'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

const FALLBACK_HELP: Record<FallbackPolicy, string> = {
  system: 'The system chooses the next output.',
  priority:
    'The first connected output in the list plays. When none is connected, the system chooses.',
  builtin: 'The built-in speakers play. Without any, the system chooses.',
  previous: 'The output you used before plays. When it is missing, the system chooses.',
  silence:
    'The next output is muted until Neutrafi goes back to the lost one, you choose an output, or you quit Neutrafi.',
}
const RETURN_HELP =
  'Neutrafi goes back to the lost output when it reappears, unless you chose another one since.'

/** The devices a group plays on, in words. */
function groupOutputs(state: OutputsState, group: OutputGroup): string {
  const names = group.destinations.map(({ routeId }) => {
    const route = state.routes.find((entry) => entry.id === routeId)
    return state.devices.find((device) => device.id === route?.deviceId)?.name ?? routeId
  })
  return new Intl.ListFormat('en').format(names)
}

export function DevicesView({
  state,
  sound,
  onState,
  onNotice,
  onReload,
}: {
  state: OutputsState
  sound: (id: string) => ReactNode
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
  /** Resolves to false when the read failed. */
  onReload: () => Promise<boolean>
}) {
  const [sampleRateDevice, setSampleRateDevice] = useState<AudioDevice | null>(null)
  const [lostOpen, setLostOpen] = useState(false)
  const [scanning, setScanning] = useState(false)
  const lostShown = useRef(false)
  const view = useOutputView()
  // Outputs that share a name are numbered, here as in the output menu.
  const devices = state.devices.map((device) => ({
    ...device,
    name: view.outputs.find(({ id }) => id === device.id)?.name ?? device.name,
  }))
  const outputs = devices.filter((device) => device.kind === 'output')
  const usedBefore = view.outputs.filter(
    ({ id, kind }) => kind === 'device' && !state.devices.some((device) => device.id === id),
  )
  const disconnected = outputs.find((device) => !device.connected) ?? null
  const group = playingGroup(state)
  const active = group
    ? null
    : (outputs.find((device) => device.id === state.activeOutputId) ?? null)
  const fallback = outputs.find((device) => device.connected) ?? null

  useEffect(() => {
    if (disconnected && !lostShown.current) {
      lostShown.current = true
      setLostOpen(true)
    }
  }, [disconnected])

  const run = async (action: () => Promise<OutputsState>, notice?: string): Promise<boolean> => {
    try {
      onState(await action())
      if (notice) onNotice(notice)
      return true
    } catch (error) {
      onNotice(messageOf(error))
      return false
    }
  }

  const scan = async () => {
    setScanning(true)
    try {
      if (await onReload()) onNotice('Scan complete. Stereo outputs are up to date.')
    } finally {
      setScanning(false)
    }
  }

  return (
    <div className="mt-5">
      {group && (
        <section className="nf-card mb-5 p-5" aria-labelledby="group-in-use-title">
          <h2 id="group-in-use-title" className="text-[15px] font-semibold">
            {group.name}
          </h2>
          <p className="nf-meta mt-0.5">In use</p>
          <p className="mt-3 text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            This group plays on {groupOutputs(state, group)}. Choose an output below to end the
            group.
          </p>
        </section>
      )}
      {active?.connected && (
        <SignalPathCard
          device={active}
          route={routeInUse(state)}
          platform={state.platform}
          surveyActive={state.surveyActive}
          onState={onState}
          onNotice={onNotice}
        />
      )}
      <div className="flex flex-wrap items-center justify-between gap-2 px-1">
        <div>
          <h2 className="text-[15px] font-semibold">Stereo outputs</h2>
          <p className="nf-meta mt-0.5">
            {outputs.length} found ·{' '}
            {group || active ? `${(group ?? active)?.name} active` : 'none active'} · only stereo
            outputs appear
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <div>
            <div className="flex items-center gap-2">
              <Switch
                id="follow-system-output"
                checked={state.followSystemOutput}
                onCheckedChange={(enabled) => void run(() => setFollowSystemOutput(enabled))}
                aria-label="Follow system output"
              />
              <label htmlFor="follow-system-output" className="text-[12.5px]">
                Follow system output
              </label>
            </div>
            <p className="nf-meta mt-1 max-w-[280px] leading-4">
              When off, Neutrafi keeps the output you chose and switches back if the system changes
              it.
            </p>
          </div>
          <Button type="button" variant="secondary" size="sm" onClick={() => void scan()}>
            <RefreshCw
              className={scanning ? 'h-3.5 w-3.5 animate-spin' : 'h-3.5 w-3.5'}
              aria-hidden="true"
            />
            Scan again
          </Button>
        </div>
      </div>

      {disconnected && (
        <div role="status" className="nf-note mt-3 flex-wrap items-center" data-tone="warning">
          <Unplug aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <p className="nf-note-title">{disconnected.name} is disconnected</p>
            <p>
              Playing through {(group ?? active)?.name ?? 'the system default'}, with its own sound.
              The sound of {disconnected.name} and the Compare pair are kept; routes wait for a
              rebind.
            </p>
          </div>
          <Button type="button" variant="secondary" size="sm" onClick={() => setLostOpen(true)}>
            Show recovery
          </Button>
        </div>
      )}

      {outputs.length === 0 ? (
        <div className="mt-3">
          <EmptyState
            title="No stereo output found"
            body="Connect an interface, wake a device, or check the cable. Only stereo outputs appear here."
            icon={<Unplug className="h-5 w-5" aria-hidden="true" />}
            action={
              <Button type="button" size="sm" onClick={() => void scan()}>
                Scan again
              </Button>
            }
          />
        </div>
      ) : (
        <ul
          aria-label="Audio devices"
          className="nf-card mt-3 divide-y divide-[var(--nf-ink-line)] overflow-hidden !p-0"
        >
          {devices.map((device) => (
            <DeviceRow
              key={device.id}
              device={device}
              selected={!group && device.id === (view.playing?.id ?? state.activeOutputId)}
              sound={sound(device.id)}
              platform={state.platform}
              surveyActive={state.surveyActive}
              onUse={() =>
                void run(
                  () => selectOutput(device.id),
                  `Sound now plays on ${device.name}, with its own correction, target and EQ.`,
                ).then((done) => {
                  if (done) view.view(null)
                })
              }
              onSampleRate={() => setSampleRateDevice(device)}
              onVolumeInput={(percent) => {
                void setDeviceVolume(device.id, percent).catch((error) =>
                  onNotice(messageOf(error)),
                )
              }}
              onVolumeSettled={() => void onReload()}
              onMuteChange={(muted) => void run(() => setDeviceMute(device.id, muted))}
              onState={onState}
              onNotice={onNotice}
            />
          ))}
        </ul>
      )}

      {usedBefore.length > 0 && (
        <details className="nf-card mt-3 !p-0">
          <summary className="cursor-pointer select-none px-5 py-3 text-[13px] font-medium">
            Outputs used before ({usedBefore.length})
          </summary>
          <ul
            aria-label="Outputs used before"
            className="divide-y divide-[var(--nf-ink-line)] border-t border-[var(--nf-ink-line)]"
          >
            {usedBefore.map((output) => (
              <li key={output.id} className="px-5 py-3">
                <p className="truncate text-[13.5px] font-semibold">{output.name}</p>
                <p className="nf-meta">Not connected. Its sound is kept.</p>
                {sound(output.id)}
              </li>
            ))}
          </ul>
        </details>
      )}

      <section className="nf-card mt-4 p-5" aria-labelledby="fallback-title">
        <h2 id="fallback-title" className="text-[15px] font-semibold">
          When an output disconnects
        </h2>
        <div className="mt-3 flex flex-wrap items-end gap-x-6 gap-y-3">
          <label className="flex flex-col gap-1.5 text-[12px] text-[var(--nf-color-text-secondary)]">
            Fallback
            <select
              className="nf-select min-w-[210px]"
              aria-label="When an output disconnects"
              value={state.fallback}
              onChange={(event) =>
                void run(() => setFallback(event.target.value as FallbackPolicy))
              }
            >
              <option value="system">System default</option>
              <option value="priority">Priority list</option>
              <option value="builtin">Built-in speakers</option>
              <option value="previous">Previous output</option>
              <option value="silence">Silence</option>
            </select>
          </label>
          <div className="flex h-8 items-center gap-2">
            <Switch
              id="return-when-reappears"
              checked={state.returnWhenReappears}
              onCheckedChange={(enabled) => void run(() => setReturnWhenReappears(enabled))}
              aria-label="Return when it reappears"
            />
            <label htmlFor="return-when-reappears" className="text-[12.5px]">
              Return when it reappears
            </label>
          </div>
        </div>
        {state.fallback === 'priority' && (
          <PriorityList
            priority={state.priority}
            outputs={outputs}
            onCommit={(next) => run(() => setPriority(next), 'Priority list saved.')}
          />
        )}
        <p className="nf-meta mt-3 leading-4">
          {FALLBACK_HELP[state.fallback]} {state.returnWhenReappears && RETURN_HELP} The new output
          plays with its own correction, target and EQ. Nothing switches while a measurement runs.
        </p>
        <p className="nf-meta mt-1 leading-4">
          Rate changes are disabled while a measurement is running. {sampleRateNote(state.platform)}
        </p>
      </section>

      {!supportsSampleRateChange(state.platform) && (
        <PlatformNote className="mt-3" title="Sample rate is read-only here">
          Windows changes the device rate in the OS. Neutrafi still reports it here so every route
          shows the truth.
        </PlatformNote>
      )}

      {state.surveyActive && (
        <PlatformNote tone="warning" className="mt-2" title="Measurement is running">
          Finish or exit the measurement before changing an output rate. Measurement depends on a
          stable clock.
        </PlatformNote>
      )}

      {sampleRateDevice && (
        <FormatChangeDialog
          kind="rate"
          device={sampleRateDevice}
          platform={state.platform}
          surveyActive={state.surveyActive}
          current={sampleRateDevice.sampleRate}
          options={
            state.platform === 'linux'
              ? [...rateOptions(sampleRateDevice), SYSTEM_DEFAULT]
              : rateOptions(sampleRateDevice)
          }
          onClose={() => setSampleRateDevice(null)}
          onConfirm={async (rate) => {
            const next = await changeSampleRate(sampleRateDevice.id, rate)
            onState(next)
            onNotice(
              rate === SYSTEM_DEFAULT
                ? `${sampleRateDevice.name} uses the system rate again.`
                : `${sampleRateDevice.name} is now ${(rate / 1000).toFixed(1)} kHz. Every app using it changed.`,
            )
          }}
        />
      )}

      {lostOpen && disconnected && (
        <DeviceLostDialog
          device={disconnected}
          fallback={active}
          onChooseAnother={() => {
            if (fallback) {
              void run(() => selectOutput(fallback.id), `Now playing through ${fallback.name}.`)
            }
            setLostOpen(false)
          }}
          onRetry={() => {
            setLostOpen(false)
            void scan()
          }}
          onKeepPlaying={() => setLostOpen(false)}
        />
      )}
    </div>
  )
}
