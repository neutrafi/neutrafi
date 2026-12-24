import {
  formatBalance,
  formatTrimDb,
  isPlainRoute,
  routeModeLabel,
  type AudioDevice,
  type OutputFormat,
  type OutputRoute,
} from '@/lib/outputsApi'
import type { VolumeChange } from '@/lib/volumeApi'
import type { CorrectionSnapshot } from '@/types'
import { formatDb, kHz } from './formatModel'

export interface SignalStep {
  id: 'source' | 'mixer' | 'neutrafi' | 'volume' | 'route' | 'output'
  label: string
  value: string
  /** One line on what the step does. */
  line: string
  /** True when this step changes the samples; the card draws a warning edge. */
  changesSamples: boolean
}

export interface SignalInputs {
  device: AudioDevice
  format: OutputFormat | null
  correction: CorrectionSnapshot | null
  /** System audio runs, so the sound goes through Neutrafi. */
  running: boolean
  /** Neutrafi stopped on an error; the original sound plays. */
  faulted: boolean
  volume: VolumeChange | null
  /** The route of the output in use, if it has one. */
  route: OutputRoute | null
}

/** What the correction, the target and the EQ do to the samples, from the backend's own numbers. */
function neutrafiStep({
  correction,
  running,
  faulted,
}: Pick<SignalInputs, 'correction' | 'running' | 'faulted'>): SignalStep {
  const step = (value: string, line: string, changesSamples = false): SignalStep => ({
    id: 'neutrafi',
    label: 'Neutrafi',
    value,
    line,
    changesSamples,
  })
  if (!correction) return step('Unknown', 'The status is not loaded yet.')
  if (!correction.settings.enabled) return step('Off', 'Sound is not changed.')
  if (!running) return step('Not running', 'Sound is not changed.')
  if (faulted) return step('Stopped', 'Neutrafi hit an error. Sound is not changed.')

  const { bypassed, stageCount, eqHeard, eqActive, targetActive, headroomDb } = correction
  const parts: string[] = []
  if (!bypassed && stageCount > 0) {
    parts.push(stageCount === 1 ? '1 filter' : `${stageCount} filters`)
  }
  if (eqHeard && targetActive) parts.push('target')
  if (eqHeard && eqActive) parts.push('your EQ')
  if (headroomDb <= -0.05) {
    parts.push(bypassed ? `level ${formatDb(headroomDb)}` : `${formatDb(headroomDb)} headroom`)
  }
  return step(
    bypassed ? 'Bypassed' : 'On',
    parts.length > 0 ? parts.join(' · ') : 'Nothing to apply. Sound is not changed.',
    parts.length > 0,
  )
}

/** What the route does with the sound. A route that changes nothing is no step. */
function routeStep({
  route,
  running,
  faulted,
}: Pick<SignalInputs, 'route' | 'running' | 'faulted'>): SignalStep[] {
  if (!route || isPlainRoute(route)) return []
  const step = (value: string, line: string, changesSamples = false): SignalStep[] => [
    { id: 'route', label: 'Route', value, line, changesSamples },
  ]
  if (!running) return step('Not running', 'Sound plays without this route.')
  const channels = `Channels ${route.leftChannel}–${route.rightChannel}`
  if (faulted) return step(channels, 'Neutrafi hit an error. Only the channels are used.')
  const parts = [
    route.mode === 'stereo' ? null : routeModeLabel(route.mode),
    route.trimDb === 0 ? null : `trim ${formatTrimDb(route.trimDb)}`,
    route.balance === 0 ? null : `balance ${formatBalance(route.balance)}`,
  ].filter((part) => part !== null)
  return step(channels, parts.join(' · ') || 'Samples are not changed.', parts.length > 0)
}

/**
 * The steps from the app to the device, with only the facts Neutrafi knows.
 * A fact it cannot read is shown as "Unknown", never guessed.
 */
export function signalSteps({
  device,
  format,
  correction,
  running,
  faulted,
  volume,
  route,
}: SignalInputs): SignalStep[] {
  const rate = kHz(device.sampleRate)
  const bits = format?.bitDepth ?? null
  const buffer = format?.bufferFrames ?? null

  let volumeStep: SignalStep
  if (!volume) {
    volumeStep = {
      id: 'volume',
      label: 'Volume',
      value: 'Unknown',
      line: 'The volume is not read yet.',
      changesSamples: false,
    }
  } else if (!volume.adjustable) {
    volumeStep = {
      id: 'volume',
      label: 'Volume',
      value: 'None',
      line: 'This output has no volume of its own. Samples are not changed.',
      changesSamples: false,
    }
  } else {
    const software = volume.path === 'software'
    const system = volume.path === 'system'
    const lowers = volume.level < 1 || volume.muted
    volumeStep = {
      id: 'volume',
      label: 'Volume',
      value: volume.muted ? 'Muted' : `${Math.round(volume.level * 100)}%`,
      line: software
        ? `Neutrafi's own gain. ${lowers ? 'Changes the samples.' : 'Samples are not changed.'}`
        : system
          ? 'Set by the system mixer, which has no device control here. Changes the samples.'
          : 'Set on the device. Samples are not changed.',
      changesSamples: (software && lowers) || system,
    }
  }

  return [
    {
      id: 'source',
      label: 'Source',
      value: 'Unknown',
      line: "The app's own sample rate. Neutrafi does not read it.",
      changesSamples: false,
    },
    {
      id: 'mixer',
      label: 'System mixer',
      value: rate,
      line: 'Mixes every app. Apps at another rate are converted.',
      changesSamples: true,
    },
    neutrafiStep({ correction, running, faulted }),
    volumeStep,
    ...routeStep({ route, running, faulted }),
    {
      id: 'output',
      label: 'Output',
      value: `${rate} · ${bits === null ? 'Unknown' : `${bits}-bit`}`,
      line: `What the device receives. Buffer: ${buffer === null ? 'Unknown' : `${buffer} frames`}.`,
      changesSamples: false,
    },
  ]
}
