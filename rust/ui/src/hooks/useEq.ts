import { useCallback, useEffect, useRef, useState } from 'react'
import type { GlobalEq, ParametricBand, ToastMessage, UiState } from '../types'
import { defaultBand, defaultUiState, responseCurves } from '../lib/eq'
import { clampBand, EQ_LIMITS } from '../lib/eqGraph'
import { EqHistory, type EqEdit } from '../lib/eqHistory'
import * as api from '../lib/api'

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
  /** The library entry, when a step back or forward changes that too. */
  entryId?: string | null
  /** What to say once it is applied. */
  done: string
}

/** The control an edit came from; null for one that is a step of its own. */
type Control = Pick<EqEdit, 'control' | 'field'> | null

/**
 * The EQ of one output: `viewed`, or for null the one that plays, also when
 * another one starts to play. An edit always goes to the output it was made for.
 */
export function useEq(viewed: string | null = null) {
  const [snapshot, setSnapshot] = useState<UiState>(defaultUiState)
  /** Set when the saved EQ could not be read; the editor must not be used then. */
  const [loadError, setLoadError] = useState<string | null>(null)
  const [toast, setToast] = useState<ToastMessage>(LOADING)
  const settingsRef = useRef<GlobalEq>(snapshot.settings)
  const entryRef = useRef<string | null>(snapshot.entryId)
  const [history] = useState(() => new EqHistory())
  const [steps, setSteps] = useState({ undo: false, redo: false })
  const pointer = useRef({ press: 0, held: false })
  const pending = useRef<PendingEdit | null>(null)
  const timer = useRef<number | null>(null)
  /** Counts local changes; an answer to an older one is dropped. */
  const generation = useRef(0)
  /** Commands on their way that replace the whole EQ. */
  const replacing = useRef(0)
  const loads = useRef(0)
  /** The output in `snapshot`. Callbacks made for another one change nothing. */
  const shown = useRef('')
  const { output } = snapshot

  useEffect(() => {
    settingsRef.current = snapshot.settings
  }, [snapshot.settings])

  // A drag is one step from press to release, however long the pointer rests.
  useEffect(() => {
    const down = (event: PointerEvent) => {
      // A second finger belongs to the drag of the first.
      if (pointer.current.held && !event.isPrimary) return
      pointer.current = { press: pointer.current.press + 1, held: true }
    }
    const up = () => (pointer.current = { ...pointer.current, held: false })
    window.addEventListener('pointerdown', down, true)
    // Not captured: the control makes its last move when the pointer goes up.
    window.addEventListener('pointerup', up)
    window.addEventListener('pointercancel', up)
    return () => {
      window.removeEventListener('pointerdown', down, true)
      window.removeEventListener('pointerup', up)
      window.removeEventListener('pointercancel', up)
    }
  }, [])

  const showSteps = useCallback(() => {
    const next = history.can(shown.current)
    setSteps((previous) =>
      previous.undo === next.undo && previous.redo === next.redo ? previous : next,
    )
  }, [history])

  const adopt = useCallback(
    (state: UiState) => {
      shown.current = state.output
      settingsRef.current = state.settings
      entryRef.current = state.entryId
      setSnapshot(state)
      history.sync(state.output, state.settings)
      showSteps()
    },
    [history, showSteps],
  )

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
      const target = edit.output || null
      const state = await (edit.entryId === undefined
        ? api.setSettings(edit.settings, target)
        : api.eqLoad(edit.settings, edit.entryId, target))
      if (request !== generation.current || edit.output !== shown.current) return
      adopt(state)
      setToast({ text: edit.done, tone: 'good' })
    } catch (error) {
      if (request !== generation.current && edit.output === shown.current) return
      setToast({ text: messageOf(error), tone: 'error' })
      // The editor shows an EQ that does not play: go back to the one that does.
      const kept = await api.getState(edit.output || null).catch(() => null)
      if (kept && request === generation.current && edit.output === shown.current) adopt(kept)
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
        if (pending.current || replacing.current > 0 || edits !== generation.current) return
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

  /** Show an EQ now, and leave it for `flush` to send. */
  const show = useCallback((edit: PendingEdit) => {
    settingsRef.current = edit.settings
    if (edit.entryId !== undefined) entryRef.current = edit.entryId
    generation.current += 1
    pending.current = edit
    setSnapshot((previous) => ({
      ...previous,
      settings: edit.settings,
      entryId: entryRef.current,
      ...responseCurves(edit.settings),
    }))
  }, [])

  const mutate = useCallback(
    (
      control: Control,
      updater: (settings: GlobalEq) => GlobalEq,
      mode: 'debounce' | 'immediate' | 'local' = 'debounce',
    ) => {
      if (output !== shown.current) return
      const before = settingsRef.current
      const next = updater(before)
      history.change(output, before, next, control && { ...control, ...pointer.current })
      showSteps()
      show({ output, settings: next, done: 'Applied' })
      if (mode === 'immediate') void flush()
      else if (mode === 'local') {
        // Live preview while dragging: update the curve, hold the engine call
        // until `commitBands` so the apply API is hit once per gesture.
        clearTimer()
      } else schedule()
    },
    [clearTimer, flush, history, output, schedule, show, showSteps],
  )

  const setPreamp = useCallback(
    (preampDb: number) => {
      mutate({ control: 'preamp', field: '' }, (settings) => ({ ...settings, preampDb }))
    },
    [mutate],
  )

  const setGraphicBand = useCallback(
    (index: number, gainDb: number) => {
      mutate({ control: `graphic:${index}`, field: '' }, (settings) => ({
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
      const control = { control: `band:${index}`, field: Object.keys(patch).join() }
      mutate(control, (settings) => ({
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
        { control: `graph:${index}`, field: Object.keys(patch).join() },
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
      mutate(
        null,
        (settings) => {
          if (settings.parametric.bands.length >= EQ_LIMITS.maxBands) return settings
          return {
            ...settings,
            parametric: {
              ...settings.parametric,
              bands: [...settings.parametric.bands, clampBand(band ?? defaultBand())],
            },
          }
        },
        'immediate',
      )
    },
    [mutate],
  )

  const removeBand = useCallback(
    (index: number) => {
      mutate(null, (settings) => ({
        ...settings,
        parametric: {
          ...settings.parametric,
          bands: settings.parametric.bands.filter((_, bandIndex) => bandIndex !== index),
        },
      }))
    },
    [mutate],
  )

  /** Go one step back or forward in the history of the shown output. */
  const step = useCallback(
    (direction: 'undo' | 'redo') => {
      // The answer to a load on its way is not in the history yet.
      if (output !== shown.current || replacing.current > 0) return
      const now = { eq: settingsRef.current, entryId: entryRef.current }
      const to = history.step(output, direction, now)
      if (!to) return
      showSteps()
      const done = direction === 'undo' ? 'EQ change undone' : 'EQ change redone'
      show({ output, settings: to.eq, entryId: to.entryId, done })
      void flush()
    },
    [flush, history, output, show, showSteps],
  )
  const undo = useCallback(() => step('undo'), [step])
  const redo = useCallback(() => step('redo'), [step])

  /** Replace the whole EQ of the shown output, unsent edits included. */
  const replace = useCallback(
    async (command: (output: string | null) => Promise<UiState>, message: string) => {
      if (output === shown.current) {
        generation.current += 1
        pending.current = null
        clearTimer()
      }
      const request = generation.current
      const before = { eq: settingsRef.current, entryId: entryRef.current }
      replacing.current += 1
      try {
        const state = await command(output || null)
        if (request !== generation.current || output !== shown.current) return
        history.replace(output, before, { eq: state.settings, entryId: state.entryId })
        adopt(state)
        setToast({ text: message, tone: 'good' })
      } catch (error) {
        setToast({ text: messageOf(error), tone: 'error' })
        throw error
      } finally {
        replacing.current -= 1
        // The views did not follow a change made elsewhere meanwhile.
        void read()
      }
    },
    [adopt, clearTimer, history, output, read],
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
      entryRef.current = state.entryId
      setSnapshot((previous) => ({ ...previous, entryId: state.entryId }))
    },
    [output],
  )

  useEffect(() => clearTimer, [clearTimer])

  return {
    snapshot,
    toast,
    loadError,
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
    undo,
    redo,
    canUndo: steps.undo,
    canRedo: steps.redo,
    refresh: read,
    loadEntry,
    setEntry,
    audition,
  }
}
