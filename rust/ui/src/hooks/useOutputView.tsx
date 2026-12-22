import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import * as api from '@/lib/api'
import {
  getOutputsState,
  selectOutput,
  setGroupPlaying,
  subscribeDeviceChanges,
  type OutputsState,
} from '@/lib/outputsApi'
import { newSound, outputEntries, type OutputEntry } from '@/lib/outputView'
import { outputSounds } from '@/lib/soundsApi'
import type { OutputSounds } from '@/types'

/** Which output the window shows. Playing and viewing are two things. */
export interface OutputView {
  outputs: OutputEntry[]
  /** The output on screen: the one the user picked, or the one that plays. */
  shown: OutputEntry | null
  playing: OutputEntry | null
  /** Whether the output on screen plays, so what is measured live belongs to it. */
  live: boolean
  /** Id of the picked output, or null while the window follows the one that plays. */
  viewed: string | null
  error: string | null
  /** Show another output, or follow the one that plays with null. Changes nothing you hear. */
  view: (id: string | null) => void
  /** Make an output play, and follow it. */
  listen: (id: string) => Promise<void>
  /** Take the sounds a command answered with. */
  adopt: (sounds: OutputSounds) => void
  refresh: () => void
}

const FOLLOWING: OutputView = {
  outputs: [],
  shown: null,
  playing: null,
  live: true,
  viewed: null,
  error: null,
  view: () => {},
  listen: () => Promise.resolve(),
  adopt: () => {},
  refresh: () => {},
}

const OutputViewContext = createContext<OutputView>(FOLLOWING)

export function OutputViewProvider({
  value,
  children,
}: {
  value: OutputView
  children: ReactNode
}) {
  return <OutputViewContext.Provider value={value}>{children}</OutputViewContext.Provider>
}

/** Without a provider the window follows the output that plays. */
export function useOutputView(): OutputView {
  return useContext(OutputViewContext)
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** The state behind the provider; one per window. */
export function useOutputViewState(): OutputView {
  const [state, setState] = useState<OutputsState | null>(null)
  const [sounds, setSounds] = useState<OutputSounds | null>(null)
  const [picked, setPicked] = useState<OutputEntry | null>(null)
  const [error, setError] = useState<string | null>(null)
  const reads = useRef(0)

  const refreshSounds = useCallback(async () => {
    const read = ++reads.current
    try {
      const next = await outputSounds()
      if (read === reads.current) setSounds(next)
    } catch (caught) {
      setError(messageOf(caught))
    }
  }, [])

  const refresh = useCallback(async () => {
    try {
      const [next] = await Promise.all([getOutputsState(), refreshSounds()])
      setState(next)
      setError(null)
    } catch (caught) {
      setError(messageOf(caught))
    }
  }, [refreshSounds])

  useEffect(() => {
    const first = window.setTimeout(() => void refresh(), 0)
    let disposed = false
    const offs: (() => void)[] = []
    const keep = (off: () => void) => {
      if (disposed) off()
      else offs.push(off)
    }
    void subscribeDeviceChanges(() => void refresh()).then(keep)
    api
      .subscribe('correction://changed', () => void refreshSounds())
      .then(keep, () => {
        // Tests without an event bridge read the sounds once.
      })
    return () => {
      disposed = true
      window.clearTimeout(first)
      offs.forEach((off) => off())
    }
  }, [refresh, refreshSounds])

  const adopt = useCallback((next: OutputSounds) => {
    reads.current += 1
    setSounds(next)
  }, [])

  const value = useMemo(() => {
    const listed = state && sounds ? outputEntries(state, sounds) : []
    const playing = listed.find((entry) => entry.playing) ?? null
    // An output that starts to play is followed; a deleted group is gone.
    const current = picked && listed.find(({ id }) => id === picked.id)
    // An unplugged output with a sound of its own is listed, so this one has none.
    const kept = picked && !current && picked.kind === 'device'
    const other: OutputEntry | null = current?.playing
      ? null
      : (current ??
        (kept ? { ...picked, connected: false, playing: false, sound: newSound() } : null))
    const outputs = other && !current ? [...listed, other] : listed
    // No output at all, or the list of them could not be read.
    const sound = sounds?.sounds[sounds.playing ?? ''] ?? newSound()
    const unlisted: OutputEntry | null = sounds && {
      id: sounds.playing ?? '',
      name: sound.name || 'No output',
      kind: 'device',
      connected: false,
      playing: true,
      sound,
    }
    return {
      outputs,
      playing,
      shown: other ?? playing ?? unlisted,
      live: other === null,
      viewed: other?.id ?? null,
    }
  }, [picked, sounds, state])

  // Forget a pick that no longer differs from the output that plays, so the
  // window follows again when that one changes.
  if (picked && sounds && state && value.viewed === null) setPicked(null)

  const { outputs } = value
  const view = useCallback(
    (id: string | null) => setPicked(outputs.find((entry) => entry.id === id) ?? null),
    [outputs],
  )

  const listen = useCallback(
    async (id: string) => {
      const entry = outputs.find((candidate) => candidate.id === id)
      setState(await (entry?.kind === 'group' ? setGroupPlaying(id, true) : selectOutput(id)))
      setPicked(null)
      await refreshSounds()
    },
    [outputs, refreshSounds],
  )

  return useMemo(
    () => ({ ...value, error, view, listen, adopt, refresh: () => void refresh() }),
    [adopt, error, listen, refresh, value, view],
  )
}
