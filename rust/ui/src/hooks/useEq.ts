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

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function useEq() {
  const [snapshot, setSnapshot] = useState<UiState>(defaultUiState)
  /** Set when the saved EQ could not be read; the editor must not be used then. */
  const [loadError, setLoadError] = useState<string | null>(null)
  const [audio, setAudio] = useState<AudioStatus>(initialAudio)
  const [toast, setToast] = useState<ToastMessage>({ text: 'Loading…', tone: 'muted' })
  const [busy, setBusy] = useState(false)
  const settingsRef = useRef<GlobalEq>(snapshot.settings)
  const audioRef = useRef<AudioStatus>(initialAudio)
  const pending = useRef<GlobalEq | null>(null)
  const timer = useRef<number | null>(null)
  const generation = useRef(0)

  useEffect(() => {
    settingsRef.current = snapshot.settings
  }, [snapshot.settings])

  useEffect(() => {
    audioRef.current = audio
  }, [audio])

  const load = useCallback(async () => {
    try {
      const state = await api.getState()
      setSnapshot(state)
      settingsRef.current = state.settings
      setLoadError(null)
      try {
        const status = await api.audioStatus()
        setAudio(status)
        audioRef.current = status
      } catch {
        // Older backends may not expose audio_status; keep preview mode.
      }
      setToast({
        text: api.isTauri ? 'EQ engine ready' : 'Preview mode — open the desktop app',
        tone: 'muted',
      })
    } catch (error) {
      setLoadError(messageOf(error))
    }
  }, [])

  useEffect(() => {
    const handle = window.setTimeout(() => {
      void load()
    }, 0)
    return () => window.clearTimeout(handle)
  }, [load])

  const flush = useCallback(async () => {
    if (timer.current !== null) {
      window.clearTimeout(timer.current)
      timer.current = null
    }
    const next = pending.current
    if (!next) return
    pending.current = null
    const requestGeneration = generation.current
    try {
      const state = await api.setSettings(next)
      if (requestGeneration !== generation.current) return
      setSnapshot(state)
      settingsRef.current = state.settings
      setToast({
        text: 'Applied',
        tone: 'good',
      })
    } catch (error) {
      if (requestGeneration !== generation.current) return
      setToast({ text: messageOf(error), tone: 'error' })
    }
  }, [])

  const schedule = useCallback(() => {
    if (timer.current !== null) window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => {
      timer.current = null
      void flush()
    }, 140)
  }, [flush])

  const mutate = useCallback(
    (
      updater: (settings: GlobalEq) => GlobalEq,
      mode: 'debounce' | 'immediate' | 'local' = 'debounce',
    ) => {
      const next = updater(settingsRef.current)
      settingsRef.current = next
      generation.current += 1
      pending.current = next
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
        if (timer.current !== null) {
          window.clearTimeout(timer.current)
          timer.current = null
        }
      } else schedule()
    },
    [flush, schedule],
  )

  const setEnabled = useCallback(
    (enabled: boolean) => {
      mutate((settings) => ({ ...settings, enabled }))
    },
    [mutate],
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

  const applyApoText = useCallback(async (text: string) => {
    generation.current += 1
    pending.current = null
    if (timer.current !== null) {
      window.clearTimeout(timer.current)
      timer.current = null
    }
    try {
      const state = await api.applyApo(text)
      setSnapshot(state)
      settingsRef.current = state.settings
      setToast({ text: 'Equalizer APO config applied.', tone: 'good' })
    } catch (error) {
      setToast({ text: messageOf(error), tone: 'error' })
      throw error
    }
  }, [])

  const exportApoText = useCallback(async () => {
    await flush()
    try {
      return await api.exportApo()
    } catch (error) {
      setToast({ text: messageOf(error), tone: 'error' })
      return ''
    }
  }, [flush])

  const resetAll = useCallback(async () => {
    generation.current += 1
    pending.current = null
    if (timer.current !== null) {
      window.clearTimeout(timer.current)
      timer.current = null
    }
    try {
      const state = await api.reset()
      setSnapshot(state)
      settingsRef.current = state.settings
      setToast({ text: 'Reset to flat.', tone: 'good' })
    } catch (error) {
      setToast({ text: messageOf(error), tone: 'error' })
    }
  }, [])

  /** Load a whole EQ (a library entry or an import) into the editor and engine. */
  const replaceSettings = useCallback(async (next: GlobalEq, message = 'EQ loaded.') => {
    generation.current += 1
    pending.current = null
    if (timer.current !== null) {
      window.clearTimeout(timer.current)
      timer.current = null
    }
    try {
      const state = await api.setSettings(next)
      setSnapshot(state)
      settingsRef.current = state.settings
      setToast({ text: message, tone: 'good' })
    } catch (error) {
      setToast({ text: messageOf(error), tone: 'error' })
      throw error
    }
  }, [])

  /**
   * Compare A/B: play `other` without changing the editor, or the editor's
   * EQ again for `null`. Pending edits are sent first so they cannot land
   * on top of B. Nothing is saved.
   */
  const audition = useCallback(
    async (other: GlobalEq | null) => {
      await flush()
      await api.setSettings(other ?? settingsRef.current)
    },
    [flush],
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

  const applyLive = useCallback(async () => {
    if (!audio.running) return
    setBusy(true)
    try {
      const status = await api.restartAudio()
      setAudio(status)
      audioRef.current = status
      setToast({ text: 'EQ updated.', tone: 'good' })
    } catch (error) {
      setToast({ text: messageOf(error), tone: 'error' })
    } finally {
      setBusy(false)
    }
  }, [audio.running])

  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current)
    },
    [],
  )

  return {
    snapshot,
    audio,
    toast,
    busy,
    loadError,
    isTauri: api.isTauri,
    setEnabled,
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
    applyLive,
    refresh: load,
    replaceSettings,
    audition,
  }
}
