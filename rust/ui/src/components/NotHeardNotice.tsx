import { VolumeX } from 'lucide-react'
import { EffectSetupNotice } from '@/components/EffectSetupNotice'
import { useCorrection } from '@/hooks/useCorrection'
import { useMainSwitch } from '@/hooks/useMainSwitch'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { SWITCH_IS_OFF, TURN_SWITCH_ON, blockedByOutput, needsSetup } from '@/lib/switchStatus'
import { SOUND_UNAVAILABLE } from '@/lib/hostApi'

/**
 * Says why the sound does not follow this page right now, with the one button
 * that brings it back. `effect` ends the sentence, as in "your EQ is not heard".
 * A short hold of the bypass shows nothing, so the page does not jump. Neither
 * does a comparison, which leaves the EQ on. A Windows output that keeps
 * correction from running gets its own reason, and a button only if one helps.
 */
export function NotHeardNotice({ effect }: { effect: string }) {
  const { enabled, latched, eqHeard, releaseBypass } = useCorrection()
  const { audio, busy, error, start } = useSystemAudio()
  const { canRun, perms, turn } = useMainSwitch()

  let reason: string
  let fix: { label: string; run: () => void } | null
  if (perms === null) return null
  if (canRun && enabled && !audio.running && blockedByOutput(audio.effectState)) {
    // The message about the output is a sentence of its own, so what is missed comes first.
    const missed = `${effect[0].toUpperCase()}${effect.slice(1)}.`
    return needsSetup(audio.effectState) ? (
      <div className="mt-3">
        <EffectSetupNotice missed={missed} />
      </div>
    ) : (
      <p role="status" className="nf-note mt-3" data-tone="warning" data-testid="not-heard-notice">
        <VolumeX aria-hidden="true" />
        <span>{`${missed} ${audio.message}`}</span>
      </p>
    )
  }
  if (!enabled) {
    reason = SWITCH_IS_OFF
    fix = { label: TURN_SWITCH_ON, run: () => void turn(true) }
  } else if (!audio.running && audio.measuring) {
    // The audio starts again by itself; a start now is refused.
    reason = 'A measurement is running'
    fix = null
  } else if (!audio.running) {
    reason = error ? 'System audio did not start' : 'System audio is not running'
    fix = { label: error ? 'Retry' : 'Start', run: () => void start() }
  } else if (latched && !eqHeard) {
    reason = 'Bypass is on'
    fix = { label: 'End bypass', run: releaseBypass }
  } else return null

  return (
    <p role="status" className="nf-note mt-3" data-tone="warning" data-testid="not-heard-notice">
      <VolumeX aria-hidden="true" />
      <span>
        {canRun ? `${reason}, so ${effect}.` : `${SOUND_UNAVAILABLE} So ${effect}.`}{' '}
        {canRun && fix && error && !audio.running && `${error} `}
        {canRun && fix && (
          <button
            type="button"
            disabled={busy}
            onClick={fix.run}
            className="font-semibold text-foreground hover:underline disabled:opacity-60"
          >
            {busy ? 'Starting…' : fix.label}
          </button>
        )}
      </span>
    </p>
  )
}
