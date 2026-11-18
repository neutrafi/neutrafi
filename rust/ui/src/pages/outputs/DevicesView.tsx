import { RefreshCw, Unplug } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { DeviceRow } from '@/components/outputs/DeviceRow'
import { DeviceLostDialog, DeviceWriteDialog } from '@/components/outputs/OutputDialogs'
import { SampleRateDialog } from '@/components/outputs/SampleRateDialog'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import {
  changeSampleRate,
  selectOutput,
  setDefaultProfile,
  setFallback,
  setFollowSystemOutput,
  setReturnWhenReappears,
  type AudioDevice,
  type FallbackPolicy,
  type OutputsState,
} from '@/lib/outputsApi'
import { sampleRateNote, supportsSampleRateChange } from '@/lib/platform'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function DevicesView({
  state,
  onState,
  onNotice,
  onReload,
}: {
  state: OutputsState
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
  onReload: () => Promise<void>
}) {
  const [sampleRateDevice, setSampleRateDevice] = useState<AudioDevice | null>(null)
  const [writeDevice, setWriteDevice] = useState<AudioDevice | null>(null)
  const [lostOpen, setLostOpen] = useState(false)
  const [scanning, setScanning] = useState(false)
  const lostShown = useRef(false)
  const outputs = state.devices.filter((device) => device.kind === 'output')
  const disconnected = outputs.find((device) => !device.connected) ?? null
  const active = outputs.find((device) => device.id === state.activeOutputId) ?? null
  const fallback = outputs.find((device) => device.connected) ?? null

  useEffect(() => {
    if (disconnected && !lostShown.current) {
      lostShown.current = true
      setLostOpen(true)
    }
  }, [disconnected])

  const run = async (action: () => Promise<OutputsState>, notice?: string) => {
    try {
      onState(await action())
      if (notice) onNotice(notice)
    } catch (error) {
      onNotice(messageOf(error))
    }
  }

  const scan = async () => {
    setScanning(true)
    try {
      await onReload()
      onNotice('Scan complete. Stereo outputs are up to date.')
    } finally {
      setScanning(false)
    }
  }

  return (
    <div className="mt-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="text-[12px] font-semibold">Stereo outputs</h2>
          <p className="font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
            {outputs.length} found · {active ? `${active.name} active` : 'none active'} · only
            stereo outputs appear
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <div className="flex items-center gap-2">
            <Switch
              id="follow-system-output"
              checked={state.followSystemOutput}
              onCheckedChange={(enabled) => void run(() => setFollowSystemOutput(enabled))}
              aria-label="Follow system output"
            />
            <label htmlFor="follow-system-output" className="text-[11px]">
              Follow system output
            </label>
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
        <div
          role="status"
          className="mt-3 flex flex-wrap items-center gap-2 rounded-field border border-[var(--nf-color-border-default)] bg-[var(--nf-color-feedback-warning-surface)] px-3 py-2 text-[10px] text-[var(--nf-color-feedback-warning)]"
        >
          <Unplug className="h-4 w-4 shrink-0" aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <p className="font-semibold">{disconnected.name} is disconnected</p>
            <p>
              Playing through {active?.name ?? 'the system default'}. The profile and A/B pair are
              kept; routes wait for a rebind.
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
          className="nf-card mt-3 divide-y divide-[var(--nf-color-border-subtle)] overflow-hidden"
        >
          {state.devices.map((device) => (
            <DeviceRow
              key={device.id}
              device={device}
              selected={device.id === state.activeOutputId}
              platform={state.platform}
              surveyActive={state.surveyActive}
              profiles={state.profiles}
              onUse={() =>
                void run(
                  () => selectOutput(device.id),
                  `Default output is now ${device.name}. The session rebuilds with a fade.`,
                )
              }
              onProfileChange={(profileId) =>
                void run(() => setDefaultProfile(device.id, profileId))
              }
              onSampleRate={() => setSampleRateDevice(device)}
              onSharedVolume={() => setWriteDevice(device)}
            />
          ))}
        </ul>
      )}

      <section className="nf-card mt-3 p-3" aria-labelledby="fallback-title">
        <h2 id="fallback-title" className="text-[12px] font-semibold">
          When an output disconnects
        </h2>
        <div className="mt-2 flex flex-wrap items-end gap-4">
          <label className="flex flex-col gap-1 text-[10px] text-[var(--nf-color-text-secondary)]">
            Fallback
            <select
              className="h-8 min-w-[190px] rounded-control border border-[var(--nf-color-border-strong)] bg-card px-2 text-[11px] text-foreground"
              aria-label="When an output disconnects"
              value={state.fallback}
              onChange={(event) =>
                void run(() => setFallback(event.target.value as FallbackPolicy))
              }
            >
              <option value="system">System default</option>
              <option value="builtin">Built-in speakers</option>
              <option value="previous">Previous output</option>
              <option value="silence">Silence (stop playback)</option>
            </select>
          </label>
          <div className="flex items-center gap-2 pb-2">
            <Switch
              id="return-when-reappears"
              checked={state.returnWhenReappears}
              onCheckedChange={(enabled) => void run(() => setReturnWhenReappears(enabled))}
              aria-label="Return when it reappears"
            />
            <label htmlFor="return-when-reappears" className="text-[11px]">
              Return when it reappears
            </label>
          </div>
        </div>
        <p className="mt-1.5 font-mono text-[9px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Off by default to avoid surprise speaker activation. Silence stops playback instead of
          rerouting. The profile is kept unless Silence is chosen.
        </p>
        <p className="mt-1 font-mono text-[9px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Rate changes are disabled while a survey is running. {sampleRateNote(state.platform)}
        </p>
      </section>

      {!supportsSampleRateChange(state.platform) && (
        <PlatformNote className="mt-3" title="Sample rate is read-only here">
          Windows and Linux change the device rate in the OS. Neutrafi still reports it here so
          every route shows the truth.
        </PlatformNote>
      )}

      {state.surveyActive && (
        <PlatformNote tone="warning" className="mt-2" title="Survey is running">
          Finish or exit the survey before changing an output rate. Measurement depends on a stable
          clock.
        </PlatformNote>
      )}

      {sampleRateDevice && (
        <SampleRateDialog
          device={sampleRateDevice}
          surveyActive={state.surveyActive}
          onClose={() => setSampleRateDevice(null)}
          onConfirm={async (rate) => {
            const next = await changeSampleRate(sampleRateDevice.id, rate)
            onState(next)
            onNotice(
              `${sampleRateDevice.name} is now ${(rate / 1000).toFixed(1)} kHz. Every app using it changed.`,
            )
          }}
        />
      )}

      {writeDevice && (
        <DeviceWriteDialog
          device={writeDevice}
          onClose={() => setWriteDevice(null)}
          onConfirm={() => {
            onNotice(`Shared volume set to 68% for ${writeDevice.name}. It stays after quit.`)
            setWriteDevice(null)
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
            onNotice('Still disconnected. Reconnect the cable, then choose Scan again.')
          }}
          onKeepPlaying={() => setLostOpen(false)}
        />
      )}
    </div>
  )
}
