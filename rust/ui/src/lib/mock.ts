import { defaultSettings, responsePoints, suggestedPreamp } from './eq'
import { FILTER_TYPES, type AudioStatus, type GlobalEq, type UiState } from '../types'

let settings = defaultSettings()

function state(): UiState {
  return {
    settings,
    suggestedPreampDb: suggestedPreamp(settings),
    sampleRate: 48000,
    response: responsePoints(settings),
    stageCount: settings.parametric.bands.filter((band) => band.enabled).length,
    bandCount: settings.parametric.bands.length,
    graphicBandCount: 10,
  }
}

function exportApo(value: GlobalEq): string {
  const lines: string[] = []
  if (Math.abs(value.preampDb) > 0.0001) lines.push(`Preamp: ${value.preampDb.toFixed(1)} dB`)
  lines.push(
    `GraphicEQ: ${value.graphic.bandsDb
      .map(
        (gain, index) =>
          `${[31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000][index]} ${gain.toFixed(1)}`,
      )
      .join('; ')}`,
  )
  for (const band of value.parametric.bands) {
    const type = FILTER_TYPES.find((item) => item.value === band.kind)?.label ?? 'PK'
    lines.push(
      `Filter: ${band.enabled ? 'ON' : 'OFF'} ${type} Fc ${band.frequencyHz.toFixed(0)} Hz` +
        `${band.gainDb ? ` Gain ${band.gainDb.toFixed(1)} dB` : ''} Q ${band.q.toFixed(2)}`,
    )
  }
  return `${lines.join('\n')}\n`
}

function audioPreview(message: string): AudioStatus {
  return { running: false, sampleRate: 0, bufferFrames: 0, message }
}

export async function mockInvoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  switch (command) {
    case 'get_state':
      return state() as T
    case 'set_settings': {
      const next = args?.settings
      if (next) settings = structuredClone(next as GlobalEq)
      return state() as T
    }
    case 'reset':
      settings = defaultSettings()
      return state() as T
    case 'export_apo':
      return exportApo(settings) as T
    case 'preview_response': {
      const frequencies = (args?.frequencies as number[] | undefined) ?? []
      return frequencies.map((hz) => {
        const point = responsePoints(settings).find((item) => item.hz === hz)
        return point?.db ?? 0
      }) as T
    }
    case 'audio_status':
    case 'start_audio':
    case 'stop_audio':
    case 'restart_audio':
      return audioPreview('Open the desktop app to route system audio.') as T
    case 'apply_apo':
      throw new Error('APO import requires the desktop app (Tauri runtime).')
    default:
      throw new Error(`unknown command: ${command}`)
  }
}
