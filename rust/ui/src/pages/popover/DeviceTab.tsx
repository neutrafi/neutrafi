import { useEffect, useState } from 'react'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
import {
  getOutputFormat,
  getOutputsState,
  selectOutput,
  subscribeDeviceChanges,
  type AudioDevice,
  type OutputsState,
} from '@/lib/outputsApi'
import { openMain } from '@/popover/trayApi'
import type { AudioStatus } from '@/types'
import { Unplug } from 'lucide-react'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/**
 * The live format in words, e.g. "48 kHz · 24-bit · buffer 256 frames (5.3 ms)".
 * Empty parts, including an unknown bit depth, are left out.
 */
export function formatLine(
  rate: number | null,
  frames: number | null,
  liveRate: number | null,
  bitDepth: number | null = null,
): string {
  const parts: string[] = []
  if (rate) parts.push(`${rate / 1000} kHz`)
  if (bitDepth) parts.push(`${bitDepth}-bit`)
  if (frames) {
    const ms = liveRate ? ` (${((frames / liveRate) * 1000).toFixed(1)} ms)` : ''
    parts.push(`buffer ${frames} frames${ms}`)
  }
  return parts.length > 0 ? parts.join(' · ') : 'Format not reported yet'
}

/**
 * The Device tab: pick the output (the same select-output call the Outputs
 * page uses), read the current rate and buffer, and open the Outputs page for
 * the format controls.
 */
export function DeviceTab({ audio }: { audio: AudioStatus }) {
  const [state, setState] = useState<OutputsState | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  // The bit depth follows the rate, so it is read again when the rate changes.
  // Keyed by output and rate: a result for an earlier key is never shown.
  const [read, setRead] = useState<{ key: string; bitDepth: number | null } | null>(null)
  const activeId = state?.groups.some((group) => group.playing)
    ? null
    : (state?.activeOutputId ?? null)
  const activeRate = state?.devices.find((device) => device.id === activeId)?.sampleRate ?? null
  const readKey = `${activeId}|${activeRate}`
  const bitDepth = read?.key === readKey ? read.bitDepth : null

  useEffect(() => {
    if (!activeId) return
    const key = `${activeId}|${activeRate}`
    let cancelled = false
    getOutputFormat(activeId).then(
      (format) => {
        if (!cancelled) setRead({ key, bitDepth: format.bitDepth })
      },
      () => {
        if (!cancelled) setRead({ key, bitDepth: null })
      },
    )
    return () => {
      cancelled = true
    }
  }, [activeId, activeRate])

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

  if (!state) {
    return (
      <p className="pt-3 text-[12px] text-[var(--nf-color-text-secondary)]">Loading outputs…</p>
    )
  }

  const outputs = state.devices.filter((device) => device.kind === 'output')
  // While a group plays, no device is the output in use, so each can be picked.
  const group = state.groups.find((entry) => entry.playing) ?? null
  const active = group
    ? null
    : (outputs.find((device) => device.id === state.activeOutputId) ?? null)
  const rate = group?.sampleRate ?? (active && active.sampleRate > 0 ? active.sampleRate : null)
  const liveRate = audio.running && audio.sampleRate > 0 ? audio.sampleRate : rate
  const frames = audio.running && audio.bufferFrames > 0 ? audio.bufferFrames : null

  return (
    <section aria-label="Output device" className="flex min-h-0 flex-1 flex-col gap-3 pt-3">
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

      <div className="flex items-center justify-between gap-3">
        <p data-testid="device-format" className="min-w-0 text-balance text-[12px] leading-4">
          {formatLine(rate, frames, liveRate, bitDepth)}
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
    </section>
  )
}
