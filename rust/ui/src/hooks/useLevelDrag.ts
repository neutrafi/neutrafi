import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { VolumeThrottle } from '@/lib/volumeThrottle'

/**
 * A level slider that follows the pointer. A drag sends at most one level per
 * 50 ms and always the last one, and a reply that arrives mid-drag cannot pull
 * the thumb back. `onChange` resolves once its level is applied.
 */
export function useLevelDrag(saved: number, onChange: (level: number) => void | Promise<void>) {
  const [draft, setDraft] = useState<number | null>(null)
  const changeRef = useRef(onChange)
  useLayoutEffect(() => {
    changeRef.current = onChange
  })
  // Created on first use from an event handler, so render never touches refs.
  const throttleRef = useRef<VolumeThrottle | null>(null)
  const throttle = () =>
    (throttleRef.current ??= new VolumeThrottle({
      intervalMs: 50,
      commit: (level) => changeRef.current(level),
    }))
  useEffect(() => () => throttleRef.current?.cancel(), [])

  const settle = () => {
    if (draft === null) return
    void throttle()
      .flush()
      .finally(() => setDraft(null))
  }
  return {
    level: draft ?? saved,
    /** Spread on the range input. */
    drag: {
      onChange: (event: { target: { value: string } }) => {
        const next = Number(event.target.value)
        setDraft(next)
        throttle().push(next)
      },
      onPointerUp: settle,
      onKeyUp: settle,
      onBlur: settle,
    },
  }
}
