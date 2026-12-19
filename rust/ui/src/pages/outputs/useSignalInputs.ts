import { useEffect, useState } from 'react'
import { getCorrection, subscribe } from '@/lib/api'
import { getVolume, subscribeVolumeChanges, type VolumeChange } from '@/lib/volumeApi'
import type { CorrectionSnapshot } from '@/types'

/** The Correction status, kept current from `correction://changed`; null until loaded. */
export function useCorrectionStatus(): CorrectionSnapshot | null {
  const [snapshot, setSnapshot] = useState<CorrectionSnapshot | null>(null)
  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    getCorrection().then(
      (next) => {
        if (!cancelled) setSnapshot(next)
      },
      () => {},
    )
    void subscribe<CorrectionSnapshot>('correction://changed', (next) => {
      if (!cancelled) setSnapshot(next)
    }).then(
      (off) => {
        if (cancelled) off()
        else unlisten = off
      },
      () => {},
    )
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])
  return snapshot
}

/** The volume of the active output, kept current from the volume events; null until read. */
export function useVolumeStatus(): VolumeChange | null {
  const [volume, setVolume] = useState<VolumeChange | null>(null)
  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    getVolume().then(
      (next) => {
        if (!cancelled && next) setVolume(next)
      },
      () => {},
    )
    void subscribeVolumeChanges((next) => {
      if (!cancelled) setVolume(next)
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])
  return volume
}
