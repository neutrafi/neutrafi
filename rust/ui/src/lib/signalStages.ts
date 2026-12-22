import type { AppsState } from './appsApi'
import type { CorrectionSnapshot } from '../types'

export const SIGNAL_STAGES = ['Apps', 'Correction', 'EQ', 'Safety', 'Output'] as const
export type SignalStage = (typeof SIGNAL_STAGES)[number]

/** Apps: a per-app level, mute or ducking the engine can apply is set. */
function appsActive(state: AppsState | null): boolean {
  if (!state) return false
  const caps = state.capabilities
  const apps = state.apps.filter((app) => app.status !== 'excluded')
  const level = caps?.perAppVolume !== false && apps.some((app) => app.level < 100)
  const mute = caps?.perAppMute !== false && apps.some((app) => app.muted)
  const ducking = caps?.ducking !== false && state.duckingEnabled && state.duckLevel < 100
  return level || mute || ducking
}

/** Whether the EQ or the target changes the sound now. */
export function eqPlays({ eqHeard, eqActive, targetActive }: CorrectionSnapshot): boolean {
  return eqHeard && (eqActive || targetActive)
}

/**
 * The lit stages of the signal path, the same in the main window and the
 * popover. Nothing lights unless audio flows to an output; then Output lights,
 * and each other stage lights while it changes the sound.
 */
export function litStages(
  live: boolean,
  correction: CorrectionSnapshot | null,
  apps: AppsState | null,
): ReadonlySet<SignalStage> {
  const lit = new Set<SignalStage>()
  if (!live) return lit
  lit.add('Output')
  if (appsActive(apps)) lit.add('Apps')
  if (!correction) return lit
  const { settings, bypassed, stageCount, headroomDb } = correction
  if (settings.enabled && !bypassed && stageCount > 0) lit.add('Correction')
  if (eqPlays(correction)) lit.add('EQ')
  if (headroomDb <= -0.05) lit.add('Safety')
  return lit
}
