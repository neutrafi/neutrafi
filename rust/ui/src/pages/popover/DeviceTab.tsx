import { useEffect, useState } from 'react'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
import {
  getOutputsState,
  playingGroup,
  selectOutput,
  subscribeDeviceChanges,
  type AudioDevice,
  type OutputsState,
} from '@/lib/outputsApi'
import { supportsSampleRateChange } from '@/lib/platform'
import { FormatPanel } from '@/pages/outputs/FormatControls'
import { bufferText } from '@/pages/outputs/formatModel'
import { openMain } from '@/popover/trayApi'
import type { AudioStatus } from '@/types'
import { Unplug } from 'lucide-react'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** The live format in words, e.g. "48 kHz · buffer 256 frames (5.3 ms)", without empty parts. */
export function formatLine(
  rate: number | null,
  frames: number | null,
  liveRate: number | null,
): string {
  const parts: string[] = []
  if (rate) parts.push(`${rate / 1000} kHz`)
  if (frames) parts.push(`buffer ${bufferText(frames, liveRate ?? 0)}`)
  return parts.length > 0 ? parts.join(' · ') : 'Format not reported yet'
}

/**
 * The Device tab: pick the output and change its format, with the same calls the
 * Outputs page uses. A playing group and Windows, where Neutrafi cannot write the
 * format, show it in words with a button to the Outputs page.
 */
export function DeviceTab({ audio }: { audio: AudioStatus }) {
  const [state, setState] = useState<OutputsState | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    const refresh = () => {
      getOutputsState().then(
        (next) => {
          if (cancelled) return
          setState(next)
          setError(null)
        },
        (caught: unknown) => {
          if (!cancelled) setError(messageOf(caught))
        },
      )
    }
    refresh()
    void subscribeDeviceChanges(refresh).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  const choose = (device: AudioDevice) => {
    setNotice(null)
    selectOutput(device.id).then(
      (next) => {
        setState(next)
        setError(null)
        setNotice(`Default output is now ${device.name}.`)
      },
      (caught: unknown) => setError(messageOf(caught)),
    )
  }

  if (!state && error) {
    return (
      <p role="alert" className="pt-3 text-[12px] leading-4 text-[var(--nf-color-feedback-danger)]">
        {`Couldn't load outputs. ${error}`}
      </p>
    )
  }
  if (!state) {
    return (
      <p className="pt-3 text-[12px] text-[var(--nf-color-text-secondary)]">Loading outputs…</p>
    )
  }

  const outputs = state.devices.filter((device) => device.kind === 'output')
  // While a group plays, no device is the output in use, so each can be picked.
  const group = playingGroup(state)
  const active = group
    ? null
    : (outputs.find((device) => device.id === state.activeOutputId) ?? null)
  const rate = group?.sampleRate ?? (active && active.sampleRate > 0 ? active.sampleRate : null)
  const liveRate = audio.running && audio.sampleRate > 0 ? audio.sampleRate : rate
  const frames = audio.running && audio.bufferFrames > 0 ? audio.bufferFrames : null

  return (
    <section
      aria-label="Output device"
      className="-mx-[15px] flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-[15px] py-3"
    >
      {error && (
        <p
          role="alert"
          className="text-[11px] leading-[14px] text-[var(--nf-color-feedback-danger)]"
        >
          {error}
        </p>
      )}
      {outputs.length === 0 ? (
        <EmptyState
          title="No stereo output found"
          body="Connect an interface, wake a device, or check the cable. Only stereo outputs appear here."
          icon={<Unplug className="h-5 w-5" aria-hidden="true" />}
        />
      ) : (
        <>
          <div className="flex flex-col gap-1.5">
            <label htmlFor="popover-output-select" className="text-[12px] font-semibold">
              Output
            </label>
            <select
              id="popover-output-select"
              className="nf-select w-full"
              value={group?.id ?? active?.id ?? ''}
              onChange={(event) => {
                const device = outputs.find((entry) => entry.id === event.target.value)
                if (device?.connected) choose(device)
              }}
            >
              {group && <option value={group.id}>{group.name}</option>}
              {active === null && group === null && (
                <option value="" disabled>
                  Choose an output
                </option>
              )}
              {outputs.map((device) => (
                <option key={device.id} value={device.id} disabled={!device.connected}>
                  {device.connected ? device.name : `${device.name} (disconnected)`}
                </option>
              ))}
            </select>
          </div>
          {notice && (
            <p
              role="status"
              className="text-[11px] leading-[14px] text-[var(--nf-color-text-secondary)]"
            >
              {notice}
            </p>
          )}
        </>
      )}

      {active && supportsSampleRateChange(state.platform) ? (
        <FormatPanel
          device={active}
          platform={state.platform}
          surveyActive={state.surveyActive}
          compact
          onState={setState}
          onNotice={setNotice}
        />
      ) : (
        <div className="flex items-center justify-between gap-3">
          <p data-testid="device-format" className="min-w-0 text-balance text-[12px] leading-4">
            {formatLine(rate, frames, liveRate)}
          </p>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            onClick={() => void openMain('outputs')}
          >
            Format…
          </Button>
        </div>
      )}
    </section>
  )
}
