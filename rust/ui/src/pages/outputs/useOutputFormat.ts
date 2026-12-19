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

/**
 * Reads the output format of one device and keeps it current. The read runs
 * again when the sample rate changes, since the format follows the rate.
 */
export function useOutputFormat(deviceId: string, sampleRate: number): OutputFormatModel {
  const [format, setFormat] = useState<OutputFormat | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    getOutputFormat(deviceId).then(
      (next) => {
        if (cancelled) return
        setFormat(next)
        setError(null)
      },
      (caught: unknown) => {
        if (!cancelled) setError(messageOf(caught))
      },
    )
    return () => {
      cancelled = true
    }
  }, [deviceId, sampleRate])

  const apply = async (change: Promise<OutputFormat>) => {
    try {
      setFormat(await change)
      setError(null)
    } catch (caught) {
      setError(messageOf(caught))
    }
  }

  return { format, error, apply }
}
