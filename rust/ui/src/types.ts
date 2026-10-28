export const GRAPHIC_FREQUENCIES = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000] as const

export type FilterKind =
  'peaking' | 'lowShelf' | 'highShelf' | 'lowPass' | 'highPass' | 'notch' | 'bandPass' | 'allPass'

export type Channel = 'both' | 'left' | 'right'

export interface ParametricBand {
  enabled: boolean
  kind: FilterKind
  frequencyHz: number
  gainDb: number
  q: number
  channel: Channel
}

export interface GraphicEq {
  enabled: boolean
  bandsDb: number[]
}

export interface ParametricEq {
  enabled: boolean
  bands: ParametricBand[]
}

export interface GlobalEq {
  enabled: boolean
  preampDb: number
  graphic: GraphicEq
  parametric: ParametricEq
}

export interface ResponsePoint {
  hz: number
  db: number
}

export interface UiState {
  settings: GlobalEq
  suggestedPreampDb: number
  sampleRate: number
  response: ResponsePoint[]
  stageCount: number
  bandCount: number
  graphicBandCount: number
}

export interface AudioStatus {
  running: boolean
  sampleRate: number
  bufferFrames: number
  message: string
}

export interface ToastMessage {
  text: string
  tone: 'muted' | 'good' | 'error'
}

export const FILTER_TYPES: ReadonlyArray<{
  value: FilterKind
  label: string
  usesGain: boolean
}> = [
  { value: 'peaking', label: 'PK', usesGain: true },
  { value: 'lowShelf', label: 'LS', usesGain: true },
  { value: 'highShelf', label: 'HS', usesGain: true },
  { value: 'lowPass', label: 'LP', usesGain: false },
  { value: 'highPass', label: 'HP', usesGain: false },
  { value: 'notch', label: 'NO', usesGain: false },
  { value: 'bandPass', label: 'BP', usesGain: false },
  { value: 'allPass', label: 'AP', usesGain: false },
]

export const CHANNELS: ReadonlyArray<{ value: Channel; label: string }> = [
  { value: 'both', label: 'B' },
  { value: 'left', label: 'L' },
  { value: 'right', label: 'R' },
]
