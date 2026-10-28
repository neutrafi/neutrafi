import { approximateResponse, defaultSettings, responsePoints, suggestedPreamp } from './eq'
import {
  FILTER_TYPES,
  GRAPHIC_FREQUENCIES,
  type AudioStatus,
  type GlobalEq,
  type ParametricBand,
  type UiState,
} from '../types'

let settings = defaultSettings()
let audioRunning = false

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

function audioStatus(): AudioStatus {
  return audioRunning
    ? {
        running: true,
        sampleRate: 48000,
        bufferFrames: 256,
        message: 'Preview audio session active.',
      }
    : {
        running: false,
        sampleRate: 0,
        bufferFrames: 0,
        message: 'Preview only — mock audio session.',
      }
}

function parseMockApo(text: string): GlobalEq {
  if (!text.trim()) throw new Error('APO config is empty')
  const next = defaultSettings()
  let found = false
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.replace(/#.*/, '').trim()
    if (!line) continue
    const preamp = /^preamp:\s*(-?\d+(?:\.\d+)?)/i.exec(line)
    if (preamp) {
      next.preampDb = Math.max(-24, Math.min(24, Number(preamp[1])))
      found = true
      continue
    }
    const graphic = /^graphiceq:\s*(.+)$/i.exec(line)
    if (graphic) {
      for (const point of graphic[1].split(';')) {
        const [hzRaw, gainRaw] = point.trim().split(/\s+/)
        const hz = Number(hzRaw)
        const gain = Number(gainRaw)
        if (!Number.isFinite(hz) || !Number.isFinite(gain)) continue
        let nearest = 0
        for (let index = 1; index < GRAPHIC_FREQUENCIES.length; index += 1) {
          if (
            Math.abs(Math.log2(hz / GRAPHIC_FREQUENCIES[index])) <
            Math.abs(Math.log2(hz / GRAPHIC_FREQUENCIES[nearest]))
          ) {
            nearest = index
          }
        }
        next.graphic.bandsDb[nearest] = Math.max(-12, Math.min(12, gain))
      }
      found = true
      continue
    }
    const filter = /^filter\s*(?:\d+)?:\s*(on|off)?\s*(\w+)?(.*)$/i.exec(line)
    if (filter) {
      const type = (filter[2] ?? 'PK').toUpperCase()
      const kind =
        type === 'PEQ' || type === 'PK'
          ? 'peaking'
          : type === 'LS' || type === 'LSC'
            ? 'lowShelf'
            : type === 'HS' || type === 'HSC'
              ? 'highShelf'
              : type === 'LP' || type === 'LPQ'
                ? 'lowPass'
                : type === 'HP' || type === 'HPQ'
                  ? 'highPass'
                  : type === 'NO'
                    ? 'notch'
                    : type === 'BP'
                      ? 'bandPass'
                      : type === 'AP'
                        ? 'allPass'
                        : null
      if (!kind) throw new Error(`unsupported filter type ${type}`)
      const rest = filter[3] ?? ''
      const freq = /Fc\s+(\d+(?:\.\d+)?)/i.exec(rest)
      const gain = /Gain\s+(-?\d+(?:\.\d+)?)/i.exec(rest)
      const q = /Q\s+(\d+(?:\.\d+)?)/i.exec(rest)
      const band: ParametricBand = {
        enabled: filter[1]?.toLowerCase() !== 'off',
        kind,
        frequencyHz: freq ? Number(freq[1]) : 1000,
        gainDb: gain ? Number(gain[1]) : 0,
        q: q ? Number(q[1]) : 0.707,
        channel: 'both',
      }
      next.parametric.bands.push(band)
      found = true
    }
  }
  if (!found) throw new Error('No supported Equalizer APO commands found')
  return next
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
      return frequencies.map((hz) => approximateResponse(settings, hz)) as T
    }
    case 'audio_status':
      return audioStatus() as T
    case 'start_audio':
    case 'restart_audio':
      audioRunning = true
      return audioStatus() as T
    case 'stop_audio':
      audioRunning = false
      return audioStatus() as T
    case 'apply_apo':
      settings = parseMockApo(String(args?.text ?? ''))
      return state() as T
    default:
      throw new Error(`unknown command: ${command}`)
  }
}
