import type { AppsState } from './appsApi'

/** Why per-app levels and mutes are limited, shared by the Apps page and the tray mixer. */
export interface PerAppAccess {
  /** True when no app level or mute can be changed right now. */
  levelsDisabled: boolean
  /** The sentence that says why, or null while levels are live. */
  disabledReason: string | null
  /** This system cannot apply per-app gain. */
  perAppUnsupported: boolean
}

/** Shown while Neutrafi steps aside for bit-perfect playback (macOS, Correction off). Linux app levels keep working. */
export const STEPPED_ASIDE_REASON =
  'App controls are paused while Neutrafi is out of the audio path. Turn Correction on to use them.'

const NO_ACCESS: PerAppAccess = {
  levelsDisabled: false,
  disabledReason: null,
  perAppUnsupported: false,
}

export function perAppAccess(state: AppsState | null): PerAppAccess {
  if (!state) return NO_ACCESS
  const permissionDenied = state.permission === 'denied'
  const processingOff = !state.processingEnabled
  const capability = state.capabilities
  const perAppUnsupported = capability ? !capability.perAppVolume : false
  const steppedAside = state.steppedAside === true
  const levelsDisabled = permissionDenied || processingOff || perAppUnsupported || steppedAside
  const disabledReason = permissionDenied
    ? 'Per-app levels are paused until System Audio Recording is allowed.'
    : steppedAside
      ? STEPPED_ASIDE_REASON
      : processingOff
        ? 'Correction is off. Saved levels apply when you turn it on.'
        : perAppUnsupported
          ? (capability?.detail ??
            'Per-app gain is not available on this system. Apps are listed read-only.')
          : null
  return { levelsDisabled, disabledReason, perAppUnsupported }
}
