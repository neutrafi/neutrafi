import { useCallback, useEffect, useRef, useState, type ComponentType, type ReactNode } from 'react'
import type { SurveyEngine, SurveyState } from '@/lib/survey'
import type { StepProps } from './shared'
import { calibrationFileFor, rememberMicForDevice } from '@/lib/deviceHints'
import { readTextFile } from '@/lib/micFile'
import {
  addMic,
  loadMicLibrary,
  savedMicFor,
  type MicLibrary,
  type SavedMic,
} from '@/lib/micLibrary'

/* ------------------------------------------------------------------ */
/* Microphone calibration files                                        */
/* ------------------------------------------------------------------ */

/**
 * The calibration-file machinery the setup card's microphone variants use:
 * importing a picked file or a saved library mic through `room_mic_import`,
 * remembering the raw file with the library, and starting from the saved file
 * that belongs to the mic when the survey opens without one. The old step's pickers now
 * live on the setup card and in the Change setup sheet.
 */
export interface MicImport {
  importing: boolean
  importError: string | null
  library: MicLibrary
  /** Import raw calibration text (a picked file or a saved library mic). */
  importText: (text: string, fileName: string) => Promise<boolean>
  /**
   * Open the OS file picker; the import runs when a file is chosen, and
   * `onImported` gets its library entry.
   */
  openPicker: (onImported?: (mic: SavedMic) => void) => void
  /** The hidden file input to render once per caller. */
  input: ReactNode
}

export function useMicImport(state: SurveyState, engine: SurveyEngine): MicImport {
  const [library, setLibrary] = useState(loadMicLibrary)
  const [importing, setImporting] = useState(false)
  const [importError, setImportError] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const onImportedRef = useRef<((mic: SavedMic) => void) | undefined>(undefined)
  const autoImported = useRef(false)

  useEffect(() => {
    const refresh = () => setLibrary(loadMicLibrary())
    window.addEventListener('neutrafi:mics-changed', refresh)
    return () => window.removeEventListener('neutrafi:mics-changed', refresh)
  }, [])

  /** One path for a picked file and for a saved mic, so both keep the same state. */
  const importText = useCallback(
    async (text: string, fileName: string): Promise<boolean> => {
      setImporting(true)
      setImportError(null)
      try {
        const ok = await engine.importMic(text, fileName)
        if (!ok) {
          // Shown beside the file, so not in the survey's notice as well.
          setImportError(
            engine.getState().error ?? 'That file could not be used as a microphone calibration.',
          )
          engine.dismissError()
          return false
        }
        return true
      } catch {
        setImportError('That file could not be used as a microphone calibration.')
        return false
      } finally {
        setImporting(false)
      }
    },
    [engine],
  )

  const handleFile = async (file: File | null | undefined) => {
    if (!file) return
    let text: string
    try {
      text = await readTextFile(file)
    } catch {
      setImportError('That file could not be read as text.')
      return
    }
    if (!(await importText(text, file.name))) return
    // The engine commits before its promise resolves, so this reads the import.
    const info = engine.getState().draft.importedMic
    if (!info) return
    const next = addMic({
      model: info.model,
      serial: info.serial,
      orientation: info.orientation,
      points: info.pointCount,
      range: `${info.minHz}–${info.maxHz} Hz`,
      fileName: info.fileName,
      calibrationText: text,
      sensitivityDb: null,
    })
    setLibrary(next)
    const saved = savedMicFor(next, { fileName: info.fileName, calibrationText: text })
    if (saved) onImportedRef.current?.(saved)
  }

  // Opening the step with no file selected starts from the saved file that
  // belongs to the mic. "No calibration file" is a choice too, and stays.
  useEffect(() => {
    if (
      autoImported.current ||
      state.draft.micId !== 'native' ||
      state.draft.setup.flatMicFor === state.draft.setup.inputUid ||
      state.draft.setup.micSource === 'phone'
    )
      return
    const selected = state.inputs.find((device) => device.uid === state.draft.setup.inputUid)
    const file = selected && calibrationFileFor(selected, library)
    if (!file) return
    const timer = window.setTimeout(() => {
      autoImported.current = true
      void importText(file.calibrationText, file.fileName)
    }, 0)
    return () => window.clearTimeout(timer)
  }, [
    importText,
    library,
    state.draft.micId,
    state.draft.setup.flatMicFor,
    state.draft.setup.inputUid,
    state.draft.setup.micSource,
    state.inputs,
  ])

  return {
    importing,
    importError,
    library,
    importText,
    openPicker: (onImported) => {
      onImportedRef.current = onImported
      inputRef.current?.click()
    },
    input: (
      <input
        ref={inputRef}
        type="file"
        accept=".txt,.csv,text/plain,text/csv"
        className="sr-only"
        aria-label="Choose a microphone calibration file"
        data-testid="survey-mic-file"
        onChange={(event) => {
          void handleFile(event.target.files?.[0])
          event.target.value = ''
        }}
      />
    ),
  }
}

/**
 * The step's screen is folded into the setup card: the file part powers the
 * microphone variants there (useMicImport), the pickers moved to the Change
 * setup sheet. This stays mounted because SurveySteps still renders it.
 */
export const MicStep: ComponentType<StepProps> = function MicStep() {
  return null
}
