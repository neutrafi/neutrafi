import { useMemo, useRef, useState, type ChangeEvent, type DragEvent } from 'react'
import { AlertTriangle, ArrowLeft, Check, FileText, Mic, Trash2, Upload } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { ResponseCurve } from '@/components/ResponseCurve'
import {
  parseMicCalibration,
  readTextFile,
  type MicCalibration,
  type MicOrientation,
  type MicParseError,
} from '@/lib/micFile'
import { defaultMicrophone } from '@/pages/calibrate/calibrateMock'
import { micCalibrationFromSummary, roomMicImport } from '@/lib/roomApi'
import { ApiError, isTauri } from '@/lib/api'
import { cn } from '@/lib/utils'

interface StoredMic {
  id: string
  model: string
  serial: string | null
  orientation: MicOrientation | null
  sensitivityDb: number | null
  range: string
  points: number
  fileName: string
  usedBy: number
}

function initialMics(): StoredMic[] {
  const hub = defaultMicrophone()
  return [
    {
      id: 'umik-1',
      model: hub.model,
      serial: hub.serial,
      orientation: hub.orientation as MicOrientation | null,
      sensitivityDb: -38,
      range: hub.range,
      points: 412,
      fileName: 'umik-1_0deg.txt',
      usedBy: hub.usedBy,
    },
    {
      id: 'm30',
      model: 'Earthworks M30',
      serial: null,
      orientation: 0,
      sensitivityDb: null,
      range: '20 Hz – 20 kHz',
      points: 286,
      fileName: 'm30-average.txt',
      usedBy: 0,
    },
  ]
}

const ORIENTATIONS: ReadonlyArray<MicOrientation> = [0, 30, 90]

export function MicrophonePage({ onBack }: { onBack: () => void }) {
  const [mics, setMics] = useState<StoredMic[]>(initialMics)
  const [defaultId, setDefaultId] = useState('umik-1')
  const [calibration, setCalibration] = useState<MicCalibration | null>(null)
  const [errors, setErrors] = useState<MicParseError[]>([])
  const [fileName, setFileName] = useState('')
  const [orientation, setOrientation] = useState<MicOrientation>(0)
  const [dragging, setDragging] = useState(false)
  const inputRef = useRef<HTMLInputElement>(null)

  const curve = useMemo(
    () => (calibration ? calibration.points.map((point) => ({ hz: point.hz, db: point.db })) : []),
    [calibration],
  )

  const handleFile = async (file: File | null | undefined) => {
    if (!file) return
    setFileName(file.name)
    try {
      const text = await readTextFile(file)
      if (isTauri) {
        try {
          const summary = await roomMicImport(text)
          const calibration = micCalibrationFromSummary(summary, file.name, text)
          setCalibration(calibration)
          setOrientation(calibration.orientation ?? 0)
          setErrors([])
        } catch (error) {
          setCalibration(null)
          setErrors([
            {
              line: error instanceof ApiError ? (error.line ?? 1) : 1,
              message: error instanceof Error ? error.message : String(error),
            },
          ])
        }
        return
      }
      const result = parseMicCalibration(text, file.name)
      if (result.ok) {
        setCalibration(result.calibration)
        setOrientation(result.calibration.orientation ?? 0)
        setErrors([])
      } else {
        setCalibration(null)
        setErrors(result.errors)
      }
    } catch {
      setCalibration(null)
      setErrors([{ line: 1, message: 'That file could not be read as text.' }])
    }
  }

  const onInput = (event: ChangeEvent<HTMLInputElement>) => {
    void handleFile(event.target.files?.[0])
    event.target.value = ''
  }

  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault()
    setDragging(false)
    void handleFile(event.dataTransfer.files?.[0])
  }

  const save = () => {
    if (!calibration) return
    const id = `${calibration.model}-${Date.now()}`
    setMics((current) => [
      ...current,
      {
        id,
        model: calibration.model,
        serial: calibration.serial,
        orientation,
        sensitivityDb: calibration.sensitivityDb,
        range: calibration.rangeLabel,
        points: calibration.pointCount,
        fileName: calibration.fileName,
        usedBy: 0,
      },
    ])
    setDefaultId(id)
    setCalibration(null)
    setFileName('')
  }

  return (
    <div className="nf-page">
      <Button variant="ghost" size="sm" onClick={onBack}>
        <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
        Calibrate
      </Button>
      <div className="mt-2 flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Microphones</h1>
          <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            Import the calibration file that came with your measurement mic. Files are copied into
            Neutrafi’s data folder and hashed; nothing is uploaded.
          </p>
        </div>
        <Button size="sm" onClick={() => inputRef.current?.click()}>
          <Upload className="h-3.5 w-3.5" aria-hidden="true" />
          Import file
        </Button>
        <input
          ref={inputRef}
          type="file"
          accept=".txt,.csv,text/plain,text/csv"
          className="sr-only"
          aria-label="Choose a microphone calibration file"
          onChange={onInput}
          data-testid="mic-file-input"
        />
      </div>

      <div
        onDragOver={(event) => {
          event.preventDefault()
          setDragging(true)
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={onDrop}
        className={cn(
          'mt-5 flex flex-col items-start gap-2 rounded-panel border border-dashed p-4 transition-colors',
          dragging
            ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
            : 'border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-raised)]',
        )}
      >
        <div className="flex items-center gap-2">
          <FileText className="h-4 w-4 text-[var(--nf-color-text-secondary)]" aria-hidden="true" />
          <p className="text-[12px] font-medium">
            Drop a TXT/CSV calibration file here, or{' '}
            <button
              type="button"
              className="text-[var(--accent)] underline-offset-2 hover:underline"
              onClick={() => inputRef.current?.click()}
            >
              choose file
            </button>
          </p>
        </div>
        <p className="text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Two columns: frequency in Hz and correction in dB. Vendor headers are read for model,
          serial, orientation and sensitivity.
        </p>
        {fileName && (
          <p className="font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
            {fileName}
            {calibration ? ` · ${calibration.pointCount} points · ${calibration.rangeLabel}` : ''}
          </p>
        )}
      </div>

      {errors.length > 0 && (
        <div
          role="alert"
          className="mt-3 rounded-panel border border-[var(--nf-color-feedback-danger)] bg-[var(--nf-color-feedback-danger-surface)] p-3"
        >
          <p className="flex items-center gap-1.5 text-[11px] font-semibold text-[var(--nf-color-feedback-danger)]">
            <AlertTriangle className="h-3.5 w-3.5" aria-hidden="true" />
            That file could not be imported
          </p>
          <ul className="mt-1.5 space-y-1">
            {errors.map((error, index) => (
              <li key={`${error.line}-${index}`} className="font-mono text-[10px] leading-4">
                Line {error.line}: {error.message}
              </li>
            ))}
          </ul>
          <p className="mt-1.5 text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
            Accepted formats: two-column Hz/dB text or CSV. Fix the line and choose the file again.
          </p>
        </div>
      )}

      {calibration && (
        <div className="mt-4 grid gap-4 lg:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)]">
          <section className="nf-card p-4" aria-labelledby="mic-preview-title">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <div>
                <p className="nf-eyebrow">Preview</p>
                <h2 id="mic-preview-title" className="mt-1 text-[15px] font-semibold">
                  {calibration.model}
                </h2>
              </div>
              <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                {calibration.pointCount} points · {calibration.rangeLabel}
              </span>
            </div>
            <div className="mt-3">
              <ResponseCurve
                response={curve}
                height={210}
                showLegend={false}
                ariaLabel="Imported microphone calibration response"
              />
            </div>
            <p className="mt-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              Raw file response · relative dB
            </p>
            {calibration.headerLines.length > 0 && (
              <pre className="mt-2 max-h-20 overflow-auto rounded-field bg-[var(--nf-color-surface-sunken)] p-2 font-mono text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
                {calibration.headerLines.slice(0, 6).join('\n')}
              </pre>
            )}
          </section>

          <section className="nf-card p-4" aria-labelledby="mic-confirm-title">
            <p className="nf-eyebrow">Confirm</p>
            <h2 id="mic-confirm-title" className="mt-1 text-[15px] font-semibold">
              Check this file
            </h2>
            <dl className="mt-3 space-y-1.5">
              <div className="flex items-baseline justify-between gap-3 border-b border-[var(--nf-color-border-subtle)] pb-1">
                <dt className="text-[10px] text-[var(--nf-color-text-secondary)]">Model</dt>
                <dd className="font-mono text-[10px]">{calibration.model}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-3 border-b border-[var(--nf-color-border-subtle)] pb-1">
                <dt className="text-[10px] text-[var(--nf-color-text-secondary)]">Serial</dt>
                <dd className="font-mono text-[10px]">{calibration.serial ?? '—'}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-3 border-b border-[var(--nf-color-border-subtle)] pb-1">
                <dt className="text-[10px] text-[var(--nf-color-text-secondary)]">Range</dt>
                <dd className="font-mono text-[10px]">{calibration.rangeLabel}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-3 border-b border-[var(--nf-color-border-subtle)] pb-1">
                <dt className="text-[10px] text-[var(--nf-color-text-secondary)]">Sensitivity</dt>
                <dd className="font-mono text-[10px]">
                  {calibration.sensitivityDb === null
                    ? 'Not specified — relative only'
                    : `${calibration.sensitivityDb.toFixed(1)} dB`}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-3 pb-1">
                <dt className="text-[10px] text-[var(--nf-color-text-secondary)]">Polarity</dt>
                <dd className="font-mono text-[10px] capitalize">{calibration.polarity}</dd>
              </div>
            </dl>

            <div className="mt-3">
              <p className="nf-label text-[11px]">Orientation</p>
              <div className="nf-segmented mt-1" role="group" aria-label="Microphone orientation">
                {ORIENTATIONS.map((value) => (
                  <button
                    key={value}
                    type="button"
                    aria-pressed={orientation === value}
                    className="nf-segment"
                    onClick={() => setOrientation(value)}
                  >
                    {value}°
                  </button>
                ))}
              </div>
              {calibration.orientation !== null && calibration.orientation !== orientation && (
                <p className="mt-1.5 flex items-start gap-1.5 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]">
                  <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                  This file says {calibration.orientation}°, you chose {orientation}°.
                </p>
              )}
            </div>

            {calibration.polarity === 'ambiguous' && (
              <p className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
                The header does not say whether the response is measured or already inverted. Saving
                keeps the file as measured.
              </p>
            )}

            <div className="mt-3 flex flex-wrap gap-2">
              <Button size="sm" onClick={save}>
                <Check className="h-3.5 w-3.5" aria-hidden="true" />
                Save microphone
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  setCalibration(null)
                  setErrors([])
                  setFileName('')
                }}
              >
                Cancel
              </Button>
            </div>
          </section>
        </div>
      )}

      <section className="nf-card mt-5 p-4" aria-labelledby="mic-list-title">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            <p className="nf-eyebrow">My files</p>
            <h2 id="mic-list-title" className="mt-1 text-[15px] font-semibold">
              Imported calibration files
            </h2>
          </div>
          <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {mics.length} files
          </span>
        </div>
        <ul className="mt-3 divide-y divide-[var(--nf-color-border-subtle)]">
          {mics.map((mic) => {
            const isDefault = mic.id === defaultId
            return (
              <li key={mic.id} className="flex flex-wrap items-center gap-2 py-2.5">
                <Mic className="h-4 w-4 text-[var(--nf-color-text-secondary)]" aria-hidden="true" />
                <div className="min-w-0 flex-1">
                  <p className="flex flex-wrap items-center gap-2 text-[11px] font-medium">
                    {mic.model}
                    {isDefault && (
                      <span className="rounded-full bg-[var(--nf-color-feedback-live-surface)] px-2 py-0.5 font-mono text-[10px] text-[var(--nf-color-feedback-live)]">
                        Default
                      </span>
                    )}
                  </p>
                  <p className="font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                    {mic.serial ? `serial ${mic.serial} · ` : 'model average · '}
                    {mic.orientation ?? '—'}° · {mic.range} · {mic.points} points · used by{' '}
                    {mic.usedBy}
                  </p>
                  <p className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                    {mic.fileName}
                  </p>
                </div>
                <Button
                  variant="secondary"
                  size="xs"
                  onClick={() => setDefaultId(mic.id)}
                  disabled={isDefault}
                >
                  {isDefault ? 'Default' : 'Use by default'}
                </Button>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`Delete ${mic.model}`}
                  onClick={() => {
                    setMics((current) => current.filter((candidate) => candidate.id !== mic.id))
                    if (isDefault)
                      setDefaultId(mics.find((candidate) => candidate.id !== mic.id)?.id ?? '')
                  }}
                >
                  <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                </Button>
              </li>
            )
          })}
        </ul>
        <p className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Only one default at a time. Saved profiles keep their own microphone hash, so switching
          the default does not rewrite them.
        </p>
      </section>
    </div>
  )
}
