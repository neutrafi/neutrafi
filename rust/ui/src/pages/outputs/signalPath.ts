import type { AudioDevice, OutputFormat } from '@/lib/outputsApi'
import type { VolumeChange } from '@/lib/volumeApi'
import type { CorrectionSnapshot } from '@/types'
import { correctionStatusWord } from '@/lib/correctionStatus'
import { formatDb, kHz } from './formatModel'

export interface SignalStep {
  id: 'source' | 'mixer' | 'correction' | 'volume' | 'output'
  label: string
  value: string
  /** One line on what the step does. */
  line: string
  /** True when this step changes the samples; the card draws a warning edge. */
  changesSamples: boolean
}

/** The live path: whether it processes audio, and whether Correction stopped on an error. */
interface LivePath {
  running: boolean
  faulted: boolean
}

export interface SignalInputs {
  audio: LivePath
  device: AudioDevice
  format: OutputFormat | null
  correction: CorrectionSnapshot | null
  volume: VolumeChange | null
}

/** Whether Correction is on, or null while its status is not loaded. */
export function correctionOn(snapshot: CorrectionSnapshot | null): boolean | null {
  return snapshot ? snapshot.settings.enabled : null
}

/** The card's status line: the app's status words, with Corrected for "Correction on". */
export function pathStatus(
  correction: CorrectionSnapshot | null,
  audio: LivePath,
  steppedAside: boolean,
): string {
  if (!correction) return 'Status unknown'
  const word = correctionStatusWord(
    correction.settings.enabled,
    correction.bypassed,
    audio.running,
    audio.faulted,
    steppedAside,
  )
  return word === 'Correction on' ? 'Corrected' : word
}

/**
 * The five steps from the app to the device, with only the facts Neutrafi
 * knows. A fact it cannot read is shown as "Unknown", never guessed.
 */
export function signalSteps({
  audio,
  device,
  format,
  correction,
  volume,
}: SignalInputs): SignalStep[] {
  const rate = kHz(device.sampleRate)
  const bits = format?.bitDepth ?? null
  const buffer = format?.bufferFrames ?? null

  let correctionStep: SignalStep
  if (!correction) {
    correctionStep = {
      id: 'correction',
      label: 'Correction',
      value: 'Unknown',
      line: 'Correction status is not loaded yet.',
      changesSamples: false,
    }
  } else if (!correction.settings.enabled) {
    correctionStep = {
      id: 'correction',
      label: 'Correction',
      value: 'Off',
      line: 'Sound is not changed.',
      changesSamples: false,
    }
  } else if (!audio.running || audio.faulted) {
    correctionStep = {
      id: 'correction',
      label: 'Correction',
      value: audio.running ? 'Stopped' : 'Not running',
      line: audio.running
        ? 'Correction hit an error. Sound is not changed.'
        : 'Neutrafi is not processing audio. Sound is not changed.',
      changesSamples: false,
    }
  } else {
    const filters = correction.stageCount
    const count = filters === 1 ? '1 filter' : `${filters} filters`
    correctionStep = {
      id: 'correction',
      label: 'Correction',
      value: correction.bypassed ? 'Bypassed' : 'On',
      line: correction.bypassed
        ? 'Held off while you listen. Sound is not changed.'
        : `${filters === 0 ? 'No filters' : count} · ${formatDb(correction.headroomDb)} headroom`,
      changesSamples: !correction.bypassed,
    }
  }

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
    volumeStep = {
      id: 'volume',
      label: 'Volume',
      value: volume.muted ? 'Muted' : `${Math.round(volume.level * 100)}%`,
      line: software
        ? "Neutrafi's own gain. Changes the samples."
        : system
          ? 'Set by the system mixer, which has no device control here. Changes the samples.'
          : 'Set on the device. Samples are not changed.',
      changesSamples: software || system,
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
    correctionStep,
    volumeStep,
    {
      id: 'output',
      label: 'Output',
      value: `${rate} · ${bits === null ? 'Unknown' : `${bits}-bit`}`,
      line: `What the device receives. Buffer: ${buffer === null ? 'Unknown' : `${buffer} frames`}.`,
      changesSamples: false,
    },
  ]
}
