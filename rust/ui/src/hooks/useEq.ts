import { useCallback, useEffect, useRef, useState } from 'react'
import type { AudioStatus, GlobalEq, ParametricBand, ToastMessage, UiState } from '../types'
import { defaultBand, defaultUiState, responsePoints, suggestedPreamp } from '../lib/eq'
import { clampBand, EQ_LIMITS } from '../lib/eqGraph'
import * as api from '../lib/api'

const initialAudio: AudioStatus = {
  running: false,
  sampleRate: 0,
  bufferFrames: 0,
  message: 'Preview only',
}

const LOADING: ToastMessage = { text: 'Loading…', tone: 'muted' }
const READY: ToastMessage = {
  text: api.isTauri ? 'EQ engine ready' : 'Preview mode — open the desktop app',
  tone: 'muted',
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** An edit the backend does not have yet, with the output it was made for. */
interface PendingEdit {
  output: string
  settings: GlobalEq
}

/**
 * The EQ of one output: `viewed`, or for null the one that plays, also when
 * another one starts to play. An edit always goes to the output it was made for.
 */
export function useEq(viewed: string | null = null) {
  const [snapshot, setSnapshot] = useState<UiState>(defaultUiState)
  /** Set when the saved EQ could not be read; the editor must not be used then. */
  const [loadError, setLoadError] = useState<string | null>(null)
  const [audio, setAudio] = useState<AudioStatus>(initialAudio)
  const [toast, setToast] = useState<ToastMessage>(LOADING)
  const [busy, setBusy] = useState(false)
  const settingsRef = useRef<GlobalEq>(snapshot.settings)
  const audioRef = useRef<AudioStatus>(initialAudio)
  const pending = useRef<PendingEdit | null>(null)
  const timer = useRef<number | null>(null)
  /** Counts local changes; an answer to an older one is dropped. */
  const generation = useRef(0)
  const loads = useRef(0)
  /** The output in `snapshot`. Callbacks made for another one change nothing. */
  const shown = useRef('')
  const { output } = snapshot

  useEffect(() => {
    settingsRef.current = snapshot.settings
  }, [snapshot.settings])

  useEffect(() => {
    audioRef.current = audio
  }, [audio])

  const adopt = useCallback((state: UiState) => {
    shown.current = state.output
    settingsRef.current = state.settings
    setSnapshot(state)
  }, [])

  const clearTimer = useCallback(() => {
    if (timer.current !== null) window.clearTimeout(timer.current)
    timer.current = null
  }, [])

  const flush = useCallback(async () => {
    clearTimer()
    const edit = pending.current
    if (!edit) return
    pending.current = null
    const request = generation.current
    try {
      const state = await api.setSettings(edit.settings, edit.output || null)
      if (request !== generation.current || edit.output !== shown.current) return
      adopt(state)
      setToast({ text: 'Applied', tone: 'good' })
    } catch (error) {
      if (request !== generation.current && edit.output === shown.current) return
      setToast({ text: messageOf(error), tone: 'error' })
    }
  }, [adopt, clearTimer])

  /** Read the EQ again. Edits it does not have yet stay, unless it is another output's. */
  const read = useCallback(async () => {
    const request = ++loads.current
    const edits = generation.current
    try {
      const state = await api.getState(viewed)
      if (request !== loads.current) return
      setLoadError(null)
      setToast((current) => (current === LOADING ? READY : current))
      if (state.output === shown.current) {
        if (pending.current || edits !== generation.current) return
      } else {
        void flush()
        generation.current += 1
      }
      adopt(state)
    } catch (error) {
      if (request === loads.current) setLoadError(messageOf(error))
    }
  }, [adopt, flush, viewed])

  useEffect(() => {
    const handle = window.setTimeout(() => void read(), 0)
    return () => window.clearTimeout(handle)
  }, [read])

  useEffect(() => {
    api.audioStatus().then(setAudio, () => {
      // Older backends may not expose audio_status; keep preview mode.
    })
  }, [])

  // The sound of an output, or the output that plays, changed.
  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    api
      .subscribe('correction://changed', () => void read())
      .then((off) => {
        if (disposed) off()
        else unlisten = off
      })
      .catch(() => {
        // Tests without an event bridge read the EQ once.
      })
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [read])

  const schedule = useCallback(() => {
    clearTimer()
    timer.current = window.setTimeout(() => void flush(), 140)
  }, [clearTimer, flush])

  const mutate = useCallback(
    (
      updater: (settings: GlobalEq) => GlobalEq,
      mode: 'debounce' | 'immediate' | 'local' = 'debounce',
    ) => {
      if (output !== shown.current) return
      const next = updater(settingsRef.current)
      settingsRef.current = next
      generation.current += 1
      pending.current = { output, settings: next }
      setSnapshot((previous) => ({
        ...previous,
        settings: next,
        suggestedPreampDb: suggestedPreamp(next),
        response: responsePoints(next),
      }))
      if (mode === 'immediate') void flush()
      else if (mode === 'local') {
        // Live preview while dragging: update the curve, hold the engine call
        // until `commitBands` so the apply API is hit once per gesture.
        clearTimer()
      } else schedule()
    },
    [clearTimer, flush, output, schedule],
  )

  const setPreamp = useCallback(
    (preampDb: number) => {
      mutate((settings) => ({ ...settings, preampDb }))
    },
    [mutate],
  )

  const setGraphicBand = useCallback(
    (index: number, gainDb: number) => {
      mutate((settings) => ({
        ...settings,
        graphic: {
          ...settings.graphic,
          bandsDb: settings.graphic.bandsDb.map((value, bandIndex) =>
            bandIndex === index ? gainDb : value,
          ),
        },
      }))
    },
    [mutate],
  )

  const setBand = useCallback(
    (index: number, patch: Partial<ParametricBand>) => {
      mutate((settings) => ({
        ...settings,
        parametric: {
          ...settings.parametric,
          bands: settings.parametric.bands.map((band, bandIndex) =>
            bandIndex === index ? { ...band, ...patch } : band,
          ),
        },
      }))
    },
    [mutate],
  )

  /** Local-only band update (no engine call) for drags, wheel and keys. */
  const previewBand = useCallback(
    (index: number, patch: Partial<ParametricBand>) => {
      mutate(
        (settings) => ({
          ...settings,
          parametric: {
            ...settings.parametric,
            bands: settings.parametric.bands.map((band, bandIndex) =>
              bandIndex === index ? { ...band, ...patch } : band,
            ),
          },
        }),
        'local',
      )
    },
    [mutate],
  )

  /** Send the previewed settings to the engine now (once per gesture). */
  const commitBands = useCallback(() => {
    void flush()
  }, [flush])

  const addBand = useCallback(
    (band?: ParametricBand) => {
      mutate((settings) => {
        if (settings.parametric.bands.length >= EQ_LIMITS.maxBands) return settings
        return {
          ...settings,
          parametric: {
            ...settings.parametric,
            bands: [...settings.parametric.bands, clampBand(band ?? defaultBand())],
          },
        }
      }, 'immediate')
    },
    [mutate],
  )

  const removeBand = useCallback(
    (index: number) => {
      mutate((settings) => ({
        ...settings,
        parametric: {
          ...settings.parametric,
          bands: settings.parametric.bands.filter((_, bandIndex) => bandIndex !== index),
        },
      }))
    },
    [mutate],
  )

  /** Replace the whole EQ of the shown output, unsent edits included. */
  const replace = useCallback(
    async (command: (output: string | null) => Promise<UiState>, message: string) => {
      if (output === shown.current) {
        generation.current += 1
        pending.current = null
        clearTimer()
      }
      const request = generation.current
      try {
        const state = await command(output || null)
        if (request !== generation.current || output !== shown.current) return
        adopt(state)
        setToast({ text: message, tone: 'good' })
      } catch (error) {
        setToast({ text: messageOf(error), tone: 'error' })
        throw error
      }
    },
    [adopt, clearTimer, output],
  )

  const applyApoText = useCallback(
    (text: string) =>
      replace((target) => api.applyApo(text, target), 'Equalizer APO config applied.'),
    [replace],
  )

  const exportApoText = useCallback(async () => {
    await flush()
    try {
      return await api.exportApo(output || null)
    } catch (error) {
      setToast({ text: messageOf(error), tone: 'error' })
      return ''
    }
  }, [flush, output])

  const resetAll = useCallback(async () => {
    // The dock shows a failure.
    await replace(api.reset, 'Reset to flat.').catch(() => {})
  }, [replace])

  /** Load a library entry, or a new EQ for a null entry, into the editor and engine. */
  const loadEntry = useCallback(
    (next: GlobalEq, entryId: string | null, message: string) =>
      replace((target) => api.eqLoad(next, entryId, target), message),
    [replace],
  )

  /**
   * Compare A/B: play `other` without changing the editor, or the editor's
   * EQ again for `null`. Pending edits are sent first, because an edit ends
   * the comparison. Nothing is saved.
   */
  const audition = useCallback(
    async (other: GlobalEq | null) => {
      await flush()
      await api.eqAudition(other)
    },
    [flush],
  )

  /** The library entry the EQ now belongs to; edits made meanwhile stay. */
  const setEntry = useCallback(
    async (entryId: string | null) => {
      const state = await api.eqSetEntry(entryId, output || null)
      if (state.output !== shown.current) return
      setSnapshot((previous) => ({ ...previous, entryId: state.entryId }))
    },
    [output],
  )

  const toggleAudio = useCallback(async () => {
    if (busy) return
    setBusy(true)
    setToast({
      text: audio.running
        ? 'Stopping system audio…'
        : 'Starting system audio… grant System Audio Recording if prompted, and start playback if idle.',
      tone: 'muted',
    })
    try {
      const status = audio.running ? await api.stopAudio() : await api.startAudio()
      setAudio(status)
      audioRef.current = status
      setToast({
        text: status.running ? 'System audio is on.' : status.message,
        tone: status.running ? 'good' : 'muted',
      })
    } catch (error) {
      setToast({ text: messageOf(error), tone: 'error' })
    } finally {
      setBusy(false)
    }
  }, [audio.running, busy])

  useEffect(() => clearTimer, [clearTimer])

  return {
    snapshot,
    audio,
    toast,
    busy,
    loadError,
    isTauri: api.isTauri,
    setPreamp,
    setGraphicBand,
    setBand,
    previewBand,
    commitBands,
    addBand,
    removeBand,
    applyApoText,
    exportApoText,
    resetAll,
    toggleAudio,
    refresh: read,
    loadEntry,
    setEntry,
    audition,
  }
}
