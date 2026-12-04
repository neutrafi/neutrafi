import { useCallback, useEffect, useState } from 'react'
import * as api from '../lib/api'
import { upsertEntry } from '../lib/eqLibrary'
import type { EqLibraryDraft, EqLibraryEntry } from '../types'

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** The Sound tab's saved and imported EQs. Mutations rethrow after showing `error`. */
export function useEqLibrary() {
  const [entries, setEntries] = useState<EqLibraryEntry[]>([])
  const [error, setError] = useState<string | null>(null)
  const [loaded, setLoaded] = useState(false)

  useEffect(() => {
    let cancelled = false
    api
      .eqLibraryList()
      .then((list) => {
        if (cancelled) return
        setEntries(list)
        setLoaded(true)
      })
      .catch((caught: unknown) => {
        if (!cancelled) setError(message(caught))
      })
    return () => {
      cancelled = true
    }
  }, [])

  const run = useCallback(async <T,>(action: () => Promise<T>): Promise<T> => {
    try {
      const result = await action()
      setError(null)
      return result
    } catch (caught) {
      setError(message(caught))
      throw caught
    }
  }, [])

  const save = useCallback(
    (draft: EqLibraryDraft) =>
      run(async () => {
        const saved = await api.eqLibrarySave(draft)
        setEntries((previous) => upsertEntry(previous, saved))
        return saved
      }),
    [run],
  )

  const rename = useCallback(
    (entry: EqLibraryEntry, name: string) =>
      run(async () => {
        const saved = await api.eqLibraryRename(entry.id, name)
        setEntries((previous) => upsertEntry(previous, saved))
        return saved
      }),
    [run],
  )

  const remove = useCallback(
    (entry: EqLibraryEntry) =>
      run(async () => {
        await api.eqLibraryDelete(entry.id)
        setEntries((previous) => previous.filter((row) => row.id !== entry.id))
      }),
    [run],
  )

  return { entries, error, loaded, save, rename, remove }
}
