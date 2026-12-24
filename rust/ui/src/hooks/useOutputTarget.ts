import { useCallback, useEffect, useRef, useState } from 'react'
import type { OutputView } from '@/hooks/useOutputView'
import { targetPresetId, targetRef, targetValues } from '@/lib/profiles'
import { setOutputTarget } from '@/lib/soundsApi'
import { presetById, type TargetPresetId, type TargetValues } from '@/lib/target'
import type { TargetRef } from '@/types'

const SAVE_DELAY_MS = 140
const FLAT: TargetRef = { preset: 'flat' }

interface Edit {
  output: string
  target: TargetRef
}

/**
 * The preference target of the output on screen. A change is saved to that
 * output as it is made, like the EQ, also when another output is shown before
 * the save has run.
 */
export function useOutputTarget({ shown, adopt }: OutputView) {
  const output = shown?.id ?? ''
  const [edit, setEdit] = useState<Edit | null>(null)
  /** The last save that failed, until that output saves again. */
  const [failure, setFailure] = useState<{ output: string; message: string } | null>(null)
  const unsaved = useRef<Edit | null>(null)
  const timer = useRef<number | null>(null)

  const save = useCallback(async () => {
    if (timer.current !== null) window.clearTimeout(timer.current)
    timer.current = null
    const next = unsaved.current
    if (!next) return
    unsaved.current = null
    try {
      adopt(await setOutputTarget(next.output, next.target))
      setFailure((current) => (current?.output === next.output ? null : current))
    } catch (caught) {
      setFailure({
        output: next.output,
        message: caught instanceof Error ? caught.message : String(caught),
      })
    }
    // Shows the saved target again, unless a newer edit waits.
    setEdit((current) => (current === next ? null : current))
  }, [adopt])

  // Another output comes on screen, or the window closes: nothing waits.
  useEffect(() => () => void save(), [output, save])

  const change = useCallback(
    (preset: TargetPresetId, values: TargetValues) => {
      const next = { output, target: targetRef(preset, values) }
      unsaved.current = next
      setEdit(next)
      if (timer.current !== null) window.clearTimeout(timer.current)
      timer.current = window.setTimeout(() => void save(), SAVE_DELAY_MS)
    },
    [output, save],
  )

  const target = edit?.output === output ? edit.target : (shown?.sound.target ?? FLAT)
  const preset = targetPresetId(target)
  const choosePreset = useCallback(
    (id: TargetPresetId) => change(id, { ...presetById(id).values }),
    [change],
  )
  const changeValues = useCallback(
    (values: TargetValues) => change(preset, values),
    [change, preset],
  )

  const error = failure?.output === output ? failure.message : null
  return { preset, values: targetValues(target), error, choosePreset, changeValues }
}
