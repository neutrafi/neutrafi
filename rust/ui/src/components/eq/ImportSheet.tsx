import { useEffect, useRef, useState, type DragEvent } from 'react'
import { CircleAlert, FileText, TriangleAlert, Upload } from 'lucide-react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import * as api from '@/lib/api'
import { ApiError } from '@/lib/api'
import type { ImportChoice, ImportSource, ImportTarget } from '@/lib/eqLibrary'
import { formatDb, responsePoints, suggestedPreamp, usesGain } from '@/lib/eq'
import { cn } from '@/lib/utils'
import { FILTER_TYPES, type EqImport } from '@/types'

interface ImportSheetProps {
  /** A file dropped on the Sound tab opens the sheet straight on its preview. */
  initial: ImportSource | null
  onClose: () => void
  /** Performs the import; a thrown error is shown in the sheet. */
  onImport: (choice: ImportChoice) => Promise<void>
}

type Status =
  | { kind: 'idle' }
  | { kind: 'loading' }
  | { kind: 'error'; message: string; line?: number }
  | { kind: 'preview'; preview: EqImport }

const TARGETS: ReadonlyArray<{ id: ImportTarget; title: string; detail: string }> = [
  {
    id: 'tone',
    title: 'Tone EQ',
    detail: 'Loads into the editor and the library. Your correction stays as it is.',
  },
  {
    id: 'correction',
    title: 'Correction for this output',
    detail: 'Saves a headphone-correction profile and switches to it. Caps +6 / −12 dB apply.',
  },
]

export async function readSource(
  file: File,
  origin: ImportSource['origin'],
): Promise<ImportSource> {
  return { text: await file.text(), name: file.name, size: file.size, origin }
}

function sentence(message: string): string {
  return message.charAt(0).toUpperCase() + message.slice(1)
}

function formatSize(bytes: number): string {
  return bytes < 1024 ? `${bytes} B` : `${(bytes / 1024).toFixed(1)} KB`
}

function formatFrequency(hz: number): string {
  return hz >= 1000 ? `${Number((hz / 1000).toFixed(2))} kHz` : `${Number(hz.toFixed(1))} Hz`
}

export function importLabel(preview: EqImport): string {
  const parts: string[] = []
  if (preview.filterCount > 0) {
    parts.push(`${preview.filterCount} ${preview.filterCount === 1 ? 'filter' : 'filters'}`)
  }
  if (preview.pointCount > 0) parts.push(`${preview.pointCount} points`)
  return `Import ${parts.join(' + ')}`
}

/** One sheet for every EQ file: choose, drop or paste; preview; then import. */
export function ImportSheet({ initial, onClose, onImport }: ImportSheetProps) {
  const inputRef = useRef<HTMLInputElement>(null)
  const [source, setSource] = useState<ImportSource | null>(initial)
  const [status, setStatus] = useState<Status>(initial ? { kind: 'loading' } : { kind: 'idle' })
  const [pasting, setPasting] = useState(false)
  const [pasteText, setPasteText] = useState('')
  const [target, setTarget] = useState<ImportTarget>('tone')
  const [autoPreamp, setAutoPreamp] = useState(true)
  const [importing, setImporting] = useState(false)
  const [importError, setImportError] = useState('')

  const preview = async (next: ImportSource) => {
    setSource(next)
    setStatus({ kind: 'loading' })
    setImportError('')
    try {
      const result = await api.eqImportPreview(next.text, next.name ?? undefined)
      setTarget('tone')
      setStatus({ kind: 'preview', preview: result })
    } catch (error) {
      setStatus({
        kind: 'error',
        message: sentence(error instanceof Error ? error.message : String(error)),
        line: error instanceof ApiError ? error.line : undefined,
      })
    }
  }

  const previewRef = useRef(preview)
  useEffect(() => {
    previewRef.current = preview
  })
  useEffect(() => {
    if (initial) void previewRef.current(initial)
  }, [initial])

  const chooseFile = async (file: File | undefined, origin: ImportSource['origin']) => {
    if (file) await preview(await readSource(file, origin))
  }

  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault()
    event.stopPropagation()
    void chooseFile(event.dataTransfer.files?.[0], 'dropped')
  }

  const reset = () => {
    setSource(null)
    setStatus({ kind: 'idle' })
    setPasting(false)
    setPasteText('')
  }

  const ready = status.kind === 'preview' ? status.preview : null
  const correctionAvailable = Boolean(ready?.correction)
  const canImport =
    ready !== null &&
    !importing &&
    !ready.overBudget &&
    (target === 'tone' || correctionAvailable)

  const runImport = async () => {
    if (!ready || !source || !canImport) return
    setImporting(true)
    setImportError('')
    try {
      await onImport({ target, preview: ready, autoPreamp, source })
    } catch (error) {
      setImportError(sentence(error instanceof Error ? error.message : String(error)))
    } finally {
      setImporting(false)
    }
  }

  return (
    <AccessibleDialog
      title="Import EQ"
      onClose={onClose}
      testId="eq-import-sheet"
      widthClass="max-w-[760px]"
      closeLabel="Close import"
      footer={
        <>
          <p className="mr-auto text-[11px] text-[var(--nf-color-text-tertiary)]">
            Nothing changes until you press Import.
          </p>
          <Button variant="outline" onClick={onClose}>
            Cancel
          </Button>
          {ready && (
            <Button onClick={() => void runImport()} disabled={!canImport}>
              {importing ? 'Importing…' : importLabel(ready)}
            </Button>
          )}
        </>
      }
    >
      <input
        ref={inputRef}
        type="file"
        className="sr-only"
        tabIndex={-1}
        aria-hidden="true"
        data-testid="eq-import-file"
        onChange={(event) => {
          void chooseFile(event.target.files?.[0], 'chosen')
          event.target.value = ''
        }}
      />

      {status.kind === 'idle' && !pasting && (
        <div
          className="flex flex-col items-center gap-2 rounded-panel border border-dashed border-[var(--nf-color-border-strong)] px-6 py-10 text-center"
          onDragOver={(event) => event.preventDefault()}
          onDrop={onDrop}
        >
          <Upload className="h-7 w-7 text-[var(--nf-color-text-secondary)]" aria-hidden="true" />
          <p className="text-[15px] font-semibold">Drop an EQ file here</p>
          <p className="text-[12px] text-[var(--nf-color-text-secondary)]">
            or paste text, or choose a file
          </p>
          <p className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            Equalizer APO · REW · AutoEQ ParametricEQ · GraphicEQ (Wavelet) · CSV
          </p>
          <div className="mt-3 flex gap-2">
            <Button onClick={() => inputRef.current?.click()}>Choose file…</Button>
            <Button variant="outline" onClick={() => setPasting(true)}>
              Paste text
            </Button>
          </div>
        </div>
      )}

      {status.kind === 'idle' && pasting && (
        <div className="flex flex-col gap-2">
          <Textarea
            autoFocus
            aria-label="EQ text to import"
            spellCheck={false}
            value={pasteText}
            onChange={(event) => setPasteText(event.target.value)}
            placeholder={'Preamp: -6.2 dB\nFilter 1: ON PK Fc 63 Hz Gain -4.5 dB Q 3.2'}
            className="min-h-[160px] bg-[var(--nf-color-surface-sunken)] font-mono text-[11px]"
          />
          <div className="flex gap-2">
            <Button
              disabled={!pasteText.trim()}
              onClick={() =>
                void preview({
                  text: pasteText,
                  name: null,
                  size: new TextEncoder().encode(pasteText).length,
                  origin: 'pasted',
                })
              }
            >
              Preview
            </Button>
            <Button variant="ghost" onClick={reset}>
              Back
            </Button>
          </div>
        </div>
      )}

      {source && status.kind !== 'idle' && (
        <div className="flex items-center gap-3 rounded-panel border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] px-3 py-2.5">
          <FileText className="h-5 w-5 text-[var(--nf-color-text-secondary)]" aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <p className="truncate text-[13px] font-semibold">{source.name ?? 'Pasted text'}</p>
            <p className="text-[11px] text-[var(--nf-color-text-tertiary)]">
              {formatSize(source.size)} · {source.origin}
            </p>
          </div>
          {ready && (
            <span
              className="rounded-chip border border-[var(--nf-color-feedback-live)] px-2 py-0.5 text-[11px] text-[var(--nf-color-feedback-live)]"
              data-testid="eq-import-format"
            >
              Detected: {ready.formatLabel}
            </span>
          )}
        </div>
      )}

      {status.kind === 'loading' && (
        <p role="status" className="mt-4 text-[12px] text-[var(--nf-color-text-secondary)]">
          Reading the file…
        </p>
      )}

      {status.kind === 'error' && (
        <div
          role="alert"
          data-testid="eq-import-error"
          className="mt-4 flex gap-2 rounded-panel border border-[var(--nf-color-feedback-danger)] bg-[var(--nf-color-feedback-danger-surface)] p-3"
        >
          <CircleAlert
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-feedback-danger)]"
            aria-hidden="true"
          />
          <div className="flex-1">
            <p className="text-[13px] font-semibold">Could not import this file</p>
            <p className="mt-0.5 font-mono text-[11px]">
              {status.line !== undefined && `Line ${status.line}: `}
              {status.message}
            </p>
            <Button className="mt-2" size="sm" variant="outline" onClick={reset}>
              Try another file
            </Button>
          </div>
        </div>
      )}

      {ready && (
        <PreviewBody
          preview={ready}
          target={target}
          onTarget={setTarget}
          autoPreamp={autoPreamp}
          onAutoPreamp={setAutoPreamp}
        />
      )}

      {importError && (
        <p role="alert" className="mt-3 text-[12px] text-[var(--nf-color-feedback-danger)]">
          {importError}
        </p>
      )}
    </AccessibleDialog>
  )
}

function PreviewBody({
  preview,
  target,
  onTarget,
  autoPreamp,
  onAutoPreamp,
}: {
  preview: EqImport
  target: ImportTarget
  onTarget: (target: ImportTarget) => void
  autoPreamp: boolean
  onAutoPreamp: (value: boolean) => void
}) {
  const bands = preview.eq.parametric.bands
  const graphic = preview.pointCount > 0
  const filtersImported = preview.filterCount
  return (
    <div className="mt-4 flex flex-col gap-4" data-testid="eq-import-preview">
      {preview.overBudget && (
        <div
          role="alert"
          data-testid="eq-import-over-budget"
          className="flex gap-2 rounded-panel border border-[var(--nf-color-feedback-danger)] bg-[var(--nf-color-feedback-danger-surface)] p-3 text-[12px]"
        >
          <CircleAlert
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-feedback-danger)]"
            aria-hidden="true"
          />
          <p>
            This file has {preview.filterCount} filters; Neutrafi holds {preview.maxFilters}. Nothing
            can be imported as it is. Remove {preview.filterCount - preview.maxFilters}{' '}
            {preview.filterCount - preview.maxFilters === 1 ? 'filter' : 'filters'} from the file,
            then import it again.
          </p>
        </div>
      )}

      <div className="grid gap-4 md:grid-cols-[minmax(0,1fr)_280px]">
        <div className="flex min-w-0 flex-col gap-3">
          <div className="rounded-panel border border-[var(--nf-color-border-subtle)] p-2">
            <ResponseCurve
              response={responsePoints(preview.eq)}
              height={150}
              compact
              showLegend={false}
              ariaLabel="Preview of the imported EQ"
            />
          </div>
          {bands.length > 0 && (
            <table className="w-full font-mono text-[11px] tabular-nums" aria-label="Filters">
              <thead className="text-left text-[10px] text-[var(--nf-color-text-tertiary)]">
                <tr>
                  <th className="py-1 font-medium">#</th>
                  <th className="font-medium">Type</th>
                  <th className="font-medium">Frequency</th>
                  <th className="font-medium">Gain</th>
                  <th className="font-medium">Q</th>
                  <th className="font-medium">
                    <span className="sr-only">State</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {bands.map((band, index) => (
                  <tr
                    key={index}
                    className={cn(
                      index % 2 === 0 && 'bg-[var(--nf-color-surface-base)]',
                      index >= preview.maxFilters && 'text-[var(--nf-color-feedback-danger)]',
                    )}
                  >
                    <td className="py-1 pl-1">{index + 1}</td>
                    <td className="font-semibold">
                      {FILTER_TYPES.find((type) => type.value === band.kind)?.label ?? band.kind}
                    </td>
                    <td>{formatFrequency(band.frequencyHz)}</td>
                    <td>{usesGain(band.kind) ? `${formatDb(band.gainDb)} dB` : '—'}</td>
                    <td>{band.q.toFixed(2)}</td>
                    <td className="text-[10px] text-[var(--nf-color-text-tertiary)]">
                      {[
                        band.enabled ? '' : 'off',
                        band.channel === 'both' ? '' : band.channel,
                        index >= preview.maxFilters ? 'over budget' : '',
                      ]
                        .filter(Boolean)
                        .join(' · ')}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {graphic && (
            <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
              {preview.pointCount} GraphicEQ points. As Tone EQ they map onto the 10-band graphic
              EQ (±12 dB); as a correction they are kept point for point.
            </p>
          )}
        </div>

        <div className="flex flex-col gap-3">
          <fieldset className="flex flex-col gap-2">
            <legend className="nf-eyebrow mb-1">Apply as</legend>
            {TARGETS.map((option) => {
              const disabled =
                preview.overBudget || (option.id !== 'tone' && preview.correction === null)
              return (
                <label
                  key={option.id}
                  className={cn(
                    'flex cursor-pointer gap-2 rounded-panel border p-2.5',
                    target === option.id
                      ? 'border-[var(--accent)] bg-[var(--accent-subtle)]'
                      : 'border-[var(--nf-color-border-subtle)]',
                    disabled && 'cursor-not-allowed opacity-55',
                  )}
                >
                  <input
                    type="radio"
                    name="eq-import-target"
                    value={option.id}
                    checked={target === option.id}
                    disabled={disabled}
                    onChange={() => onTarget(option.id)}
                    className="mt-0.5"
                  />
                  <span>
                    <span className="block text-[12px] font-semibold">{option.title}</span>
                    <span className="block text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                      {option.detail}
                    </span>
                    {option.id !== 'tone' && preview.correctionError && (
                      <span className="mt-1 block text-[11px] leading-4 text-[var(--nf-color-feedback-danger)]">
                        Not available: {preview.correctionError}
                      </span>
                    )}
                  </span>
                </label>
              )
            })}
          </fieldset>

          {target === 'tone' ? (
            <div className="flex flex-col gap-1 text-[12px]">
              <p>Preamp from file {formatDb(preview.eq.preampDb)} dB</p>
              <label className="flex items-center justify-between gap-2 text-[var(--nf-color-text-secondary)]">
                Auto preamp
                <Switch checked={autoPreamp} onCheckedChange={onAutoPreamp} aria-label="Auto preamp" />
              </label>
              {autoPreamp && (
                <p className="text-[11px] text-[var(--nf-color-text-tertiary)]">
                  Preamp will be {formatDb(suggestedPreamp(preview.eq))} dB so boosts cannot clip.
                </p>
              )}
            </div>
          ) : (
            <p className="text-[11px] text-[var(--nf-color-text-tertiary)]">
              Correction headroom is set automatically.
            </p>
          )}
        </div>
      </div>

      {preview.skipped.length > 0 && (
        <div
          role="status"
          data-testid="eq-import-skipped"
          className="flex gap-2 rounded-panel border border-[var(--nf-color-feedback-warning)] bg-[var(--nf-color-feedback-warning-surface)] p-3"
        >
          <TriangleAlert
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-feedback-warning)]"
            aria-hidden="true"
          />
          <div>
            <p className="text-[12px] font-semibold">
              {preview.skipped.length} {preview.skipped.length === 1 ? 'line' : 'lines'} skipped,{' '}
              {filtersImported} {filtersImported === 1 ? 'filter' : 'filters'} imported
            </p>
            <ul className="mt-1 font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
              {preview.skipped.map((skip) => (
                <li key={skip.line}>
                  Line {skip.line} · {skip.command}: {skip.reason}
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
    </div>
  )
}
