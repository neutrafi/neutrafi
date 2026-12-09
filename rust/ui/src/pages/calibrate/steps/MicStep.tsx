import { Panel, Hint, Segmented, type StepProps } from './shared'
import { useCallback, useEffect, useRef, useState } from 'react'
import { AlertTriangle, Check, FileText, Upload } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { MIC_FILES } from '@/lib/survey'
import { readTextFile } from '@/lib/micFile'
import { addMic, defaultMic, loadMicLibrary } from '@/lib/micLibrary'
import { cn } from '@/lib/utils'

/* ------------------------------------------------------------------ */
/* Step 2 — Microphone                                                */
/* ------------------------------------------------------------------ */

export function MicStep({ state, engine }: StepProps) {
  const selected = MIC_FILES.find((mic) => mic.id === state.draft.micId) ?? MIC_FILES[0]
  const imported = state.draft.importedMic
  const importedActive = state.draft.micId === 'imported' && imported !== null
  const fileOrientation = importedActive
    ? (imported?.orientation ?? selected.orientation)
    : selected.orientation
  const mismatch = fileOrientation !== state.draft.orientation
  const [library, setLibrary] = useState(loadMicLibrary)
  const [importing, setImporting] = useState(false)
  const [importError, setImportError] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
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
          setImportError('That file could not be used as a microphone calibration.')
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
    setLibrary(
      addMic({
        model: info.model,
        serial: info.serial,
        orientation: info.orientation,
        points: info.pointCount,
        range: `${info.minHz}–${info.maxHz} Hz`,
        fileName: info.fileName,
        calibrationText: text,
        sensitivityDb: null,
      }),
    )
  }

  // Opening the step with no file selected starts from the user's default mic.
  useEffect(() => {
    if (autoImported.current || state.draft.micId !== 'native') return
    const fallback = defaultMic(library)
    if (!fallback) return
    const timer = window.setTimeout(() => {
      autoImported.current = true
      void importText(fallback.calibrationText, fallback.fileName)
    }, 0)
    return () => window.clearTimeout(timer)
  }, [importText, library, state.draft.micId])

  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)]">
      <div className="flex flex-col gap-4">
        <Panel
          title="Input device"
          right={state.devicesBusy ? 'scanning' : `${state.inputs.length} inputs`}
        >
          {state.inputs.length === 0 ? (
            <div>
              <p className="flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]">
                <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                {state.devicesError ??
                  'No microphone inputs were found. Connect a measurement mic and refresh.'}
              </p>
              <Button
                className="mt-2"
                variant="secondary"
                size="sm"
                onClick={() => void engine.loadDevices()}
              >
                Refresh devices
              </Button>
            </div>
          ) : (
            <div className="space-y-2" role="radiogroup" aria-label="Measurement input device">
              {state.inputs.map((device) => {
                const active = device.uid === state.draft.setup.inputUid
                return (
                  <button
                    key={device.uid}
                    type="button"
                    role="radio"
                    aria-checked={active}
                    onClick={() => engine.setInput(device.uid)}
                    className={cn(
                      'nf-tile flex w-full items-start gap-3 !rounded-[14px] p-3.5 text-left',
                    )}
                  >
                    <span className="nf-radio mt-0.5" data-checked={active} aria-hidden="true">
                      {active && <Check className="h-2.5 w-2.5" />}
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="flex flex-wrap items-center gap-2">
                        <span className="text-[12px] font-semibold">{device.name}</span>
                        {device.isDefault && (
                          <span className="rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
                            System default
                          </span>
                        )}
                        {(device.inputChannels ?? 1) < 2 && (
                          <span className="nf-badge !h-5 !px-2 !text-[10.5px]" data-tone="warning">
                            No loopback
                          </span>
                        )}
                      </span>
                      <span className="mt-0.5 block font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
                        {device.transport} · {device.inputChannels} ch ·{' '}
                        {Math.round(device.nominalSampleRate)} Hz
                      </span>
                    </span>
                  </button>
                )
              })}
            </div>
          )}
          <Hint>
            USB mics run on their own clock. Without a loopback input the sweep still measures
            magnitude, and drift is reported instead of hidden.
          </Hint>
        </Panel>

        <Panel
          title="Calibration file"
          right={imported ? imported.fileName : `${library.mics.length} saved`}
        >
          <div className="space-y-2" role="radiogroup" aria-label="Microphone calibration file">
            {MIC_FILES.map((mic) => {
              const active = mic.id === state.draft.micId && !importedActive
              return (
                <button
                  key={mic.id}
                  type="button"
                  role="radio"
                  aria-checked={active}
                  onClick={() => engine.setMic(mic.id, mic.orientation)}
                  className={cn(
                    'nf-tile flex w-full items-start gap-3 !rounded-[14px] p-3.5 text-left',
                  )}
                >
                  <span className="nf-radio mt-0.5" data-checked={active} aria-hidden="true">
                    {active && <Check className="h-2.5 w-2.5" />}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="text-[12px] font-semibold">
                      {mic.model} · {mic.note}
                    </span>
                  </span>
                </button>
              )
            })}
            {library.mics.map((mic) => {
              // The file name is what importText passed in; the parsed model can differ.
              const active = importedActive && imported?.fileName === mic.fileName
              return (
                <button
                  key={mic.id}
                  type="button"
                  role="radio"
                  aria-checked={active}
                  onClick={() => void importText(mic.calibrationText, mic.fileName)}
                  className={cn(
                    'nf-tile flex w-full items-start gap-3 !rounded-[14px] p-3.5 text-left',
                  )}
                >
                  <span className="nf-radio mt-0.5" data-checked={active} aria-hidden="true">
                    {active && <Check className="h-2.5 w-2.5" />}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="text-[12px] font-semibold">{mic.model}</span>
                    <span className="mt-0.5 block font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
                      {mic.serial ? `serial ${mic.serial} · ` : ''}
                      {mic.orientation ?? 0}° · {mic.range}
                    </span>
                    <span className="mt-0.5 block text-[11px] text-[var(--nf-color-text-secondary)]">
                      {mic.fileName}
                    </span>
                  </span>
                </button>
              )
            })}
          </div>
          <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-[var(--nf-color-border-subtle)] pt-2">
            <Button
              variant="secondary"
              size="sm"
              onClick={() => inputRef.current?.click()}
              disabled={importing}
            >
              <Upload className="h-3.5 w-3.5" aria-hidden="true" />
              {importing ? 'Importing…' : 'Import calibration file'}
            </Button>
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
            <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
              Saved with the room profile
            </span>
          </div>
          {importError && (
            <p
              className="mt-2 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]"
              role="alert"
            >
              <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
              {importError}
            </p>
          )}
          {imported && (
            <p
              className="mt-2 flex items-start gap-1.5 nf-notice px-3 py-2 text-[11px] leading-4"
              data-tone="live"
              data-testid="survey-mic-imported"
            >
              <FileText className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
              {imported.model}
              {imported.serial ? ` · serial ${imported.serial}` : ''} · {imported.pointCount} points
              · {imported.minHz}–{imported.maxHz} Hz. Saved with this profile.
            </p>
          )}
          <Hint>
            The raw file is stored with the room profile and hashed, so the profile keeps the
            calibration it was measured with.
          </Hint>
        </Panel>
      </div>

      <Panel title="Orientation" right={`File says ${fileOrientation}°`}>
        <Segmented
          label="Microphone orientation"
          value={String(state.draft.orientation) as '0' | '30' | '90'}
          options={[
            { value: '0', label: '0°' },
            { value: '30', label: '30°' },
            { value: '90', label: '90°' },
          ]}
          onChange={(value) =>
            engine.setMic(importedActive ? 'imported' : selected.id, Number(value) as 0 | 30 | 90)
          }
        />
        <p
          className="mt-3 font-mono text-[11px] leading-4"
          style={{
            color: mismatch ? 'var(--nf-color-feedback-warning)' : 'var(--nf-color-text-secondary)',
          }}
        >
          {mismatch
            ? `This file says ${fileOrientation}°, you chose ${state.draft.orientation}°.`
            : `File says ${fileOrientation}° · capsule at the speaker pair.`}
        </p>
        <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Point the capsule at the centre of the speaker pair.
        </p>
        {!importedActive && (
          <Hint warn>
            No calibration file. The measurement will use the mic’s native response and relative
            levels only.
          </Hint>
        )}
      </Panel>
    </div>
  )
}
