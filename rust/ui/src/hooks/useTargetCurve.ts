import { useEffect, useRef, useState } from 'react'
import * as api from '@/lib/api'
import {
  TARGET_FREQUENCIES,
  targetParams,
  targetResponsePoints,
  targetShape,
  type TargetValues,
} from '@/lib/target'
import type { ResponsePoint } from '@/types'

/**
 * Ask the Rust `target_sample` command for the displayed target curve. The
 * client-side curve is only a placeholder until the first response arrives (and
 * the browser mock uses the same fallback).
 */
export function useTargetCurve(values: TargetValues): ResponsePoint[] {
  const [points, setPoints] = useState<ResponsePoint[]>(() => targetResponsePoints(values))
  const generation = useRef(0)
  const { bassDb, tiltDb, trebleDb, earGainDb } = values

  useEffect(() => {
    const request = generation.current + 1
    generation.current = request
    let cancelled = false
    const next = { bassDb, tiltDb, trebleDb, earGainDb }
    void api
      .targetSample(targetParams(next), TARGET_FREQUENCIES, targetShape(next))
      .then((response) => {
        if (cancelled || request !== generation.current) return
        setPoints(TARGET_FREQUENCIES.map((hz, index) => ({ hz, db: response[index] ?? 0 })))
      })
      .catch(() => {
        if (cancelled || request !== generation.current) return
        setPoints(targetResponsePoints(next))
      })
    return () => {
      cancelled = true
    }
  }, [bassDb, tiltDb, trebleDb, earGainDb])

  return points
}
