import { useCallback } from 'react'
import { useCorrection } from './useCorrection'
import { useHostPermissions } from './useHostPermissions'
import { useSystemAudio } from './useSystemAudio'

/**
 * The main switch, for every control that turns it. Turning it on also starts
 * system audio when that is idle, because nothing is heard without it.
 */
export function useMainSwitch() {
  const { setEnabled } = useCorrection()
  const { audio, start } = useSystemAudio()
  const perms = useHostPermissions()
  const canRun = perms?.liveCorrection !== false
  const running = audio.running

  const turn = useCallback(
    async (on: boolean) => {
      // In this order: audio refuses to start while the switch keeps it aside.
      await setEnabled(on)
      if (on && !running && canRun) await start()
    },
    [canRun, running, setEnabled, start],
  )

  return { canRun, perms, turn }
}
