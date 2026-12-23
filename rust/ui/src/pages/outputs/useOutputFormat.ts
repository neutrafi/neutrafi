import { useEffect, useState } from 'react'
import { getOutputFormat, type OutputFormat } from '@/lib/outputsApi'

export interface OutputFormatModel {
  format: OutputFormat | null
  /** The last read or write error, or null. */
  error: string | null
  /** Run a format write; the result replaces the format, a failure becomes `error`. */
  apply: (change: Promise<OutputFormat>) => Promise<void>
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

interface Read {
  deviceId: string
  format: OutputFormat | null
  error: string | null
}

/**
 * Reads the output format of one device and keeps it current. The read runs
 * again when the sample rate changes, since the format follows the rate, and when
 * the window gets the focus, since the tray window or another app may have changed
 * it. An answer belongs to the device it was asked for and is never shown for another.
 */
export function useOutputFormat(deviceId: string, sampleRate: number): OutputFormatModel {
  const [read, setRead] = useState<Read>({ deviceId, format: null, error: null })

  useEffect(() => {
    let cancelled = false
    const load = () => {
      getOutputFormat(deviceId).then(
        (format) => {
          if (!cancelled) setRead({ deviceId, format, error: null })
        },
        (caught: unknown) => {
          if (!cancelled) setRead((last) => failed(last, deviceId, caught))
        },
      )
    }
    load()
    window.addEventListener('focus', load)
    return () => {
      cancelled = true
      window.removeEventListener('focus', load)
    }
  }, [deviceId, sampleRate])

  const apply = async (change: Promise<OutputFormat>) => {
    const next = await change.then(
      (format) => (): Read => ({ deviceId, format, error: null }),
      (caught: unknown) => (last: Read) => failed(last, deviceId, caught),
    )
    setRead((last) => (last.deviceId === deviceId ? next(last) : last))
  }

  const current = read.deviceId === deviceId
  return { format: current ? read.format : null, error: current ? read.error : null, apply }
}

/** A failed read or write keeps this device's last format and says why. */
function failed(last: Read, deviceId: string, caught: unknown): Read {
  return {
    deviceId,
    format: last.deviceId === deviceId ? last.format : null,
    error: messageOf(caught),
  }
}
