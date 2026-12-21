import { useEffect, useId, useState } from 'react'
import { Switch } from '@/components/ui/switch'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { getConfig, subscribeConfigChanges } from '@/lib/configApi'
import type { ConfigSnapshot } from '@/lib/configTypes'
import { BIT_PERFECT_UNAVAILABLE, LIVE_CORRECTION_UNAVAILABLE } from '@/lib/hostApi'
import { setBitPerfectWhenOff } from '@/lib/outputsApi'

const HELP =
  'With Correction off, apps play straight to the device. Neutrafi leaves the audio path, and app controls pause.'
/** Linux keeps app levels and mute working while Neutrafi steps aside. */
const HELP_LINUX =
  'With Correction off, apps play straight to the device. Neutrafi leaves the audio path. App levels and mute still work.'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** Bit-perfect when Correction is off: a switch saved to `[outputs]` in config.toml. */
export function BitPerfectToggle() {
  const perms = useHostPermissions()
  const [enabled, setEnabled] = useState<boolean | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const labelId = useId()
  const helpId = useId()

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    const read = (snapshot: ConfigSnapshot) => {
      if (!cancelled) setEnabled(snapshot.config.outputs.bit_perfect_when_off)
    }
    void getConfig()
      .then(read)
      .catch((caught: unknown) => {
        if (!cancelled) setError(messageOf(caught))
      })
    void subscribeConfigChanges(read).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  // The live engine steps aside where the platform supports it; elsewhere the switch says why.
  const unavailable = perms !== null && perms.bitPerfect === false
  const legacyUnavailable =
    perms !== null && perms.bitPerfect === undefined && perms.liveCorrection === false
  const disabled = perms === null || unavailable || legacyUnavailable || enabled === null || busy

  const toggle = async (next: boolean) => {
    setBusy(true)
    try {
      await setBitPerfectWhenOff(next)
      setEnabled(next)
      setError(null)
    } catch (caught: unknown) {
      setError(messageOf(caught))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 py-2">
      <div className="min-w-0">
        <p id={labelId} className="text-[13px] font-medium">
          Bit-perfect when Correction is off
        </p>
        <p id={helpId} className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
          {unavailable
            ? BIT_PERFECT_UNAVAILABLE
            : legacyUnavailable
              ? LIVE_CORRECTION_UNAVAILABLE
              : perms?.platform === 'linux'
                ? HELP_LINUX
                : HELP}
        </p>
        {error && (
          <p role="alert" className="text-[11px] text-[var(--nf-color-feedback-danger)]">
            {error}
          </p>
        )}
      </div>
      <Switch
        aria-labelledby={labelId}
        aria-describedby={helpId}
        checked={enabled === true}
        disabled={disabled}
        onCheckedChange={(next) => void toggle(next)}
        data-testid="bit-perfect-switch"
      />
    </div>
  )
}
