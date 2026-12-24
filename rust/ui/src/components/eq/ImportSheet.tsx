import { useEffect, useRef, useState, type DragEvent } from 'react'
import { CircleAlert, CircleCheck, FileText, TriangleAlert, Upload } from 'lucide-react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { signedDb } from '@/components/EqGraph'
import { ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import * as api from '@/lib/api'
import { ApiError } from '@/lib/api'
import type { ImportChoice, ImportSource, ImportTarget } from '@/lib/eqLibrary'
import { defaultBand, formatDb, responseCurves, suggestedPreamp, usesGain } from '@/lib/eq'
import { cn } from '@/lib/utils'
import { FILTER_TYPES, GRAPHIC_FREQUENCIES, type EqImport } from '@/types'
import { OnlineSearch } from './OnlineSearch'

interface ImportSheetProps {
  /** A file dropped on the EQ tab opens the sheet straight on its preview. */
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
    id: 'eq',
    title: 'EQ',
    detail: 'Loads into the editor and the library. Your correction stays as it is.',
  },
  {
    id: 'correction',
    title: 'Correction for this output',
    detail:
      'Saves a headphone-correction profile and switches to it. Headphone imports: up to ±20 dB. Room correction: +6 / −12 dB.',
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

/** Typographic minus for display only. */
function minus(text: string): string {
  return text.replace('-', '−')
}

function importLabel(preview: EqImport): string {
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
  const [target, setTarget] = useState<ImportTarget>('eq')
  const [autoPreamp, setAutoPreamp] = useState(true)
  const [importing, setImporting] = useState(false)
  const [importError, setImportError] = useState('')

  const preview = async (next: ImportSource) => {
    setSource(next)
    setStatus({ kind: 'loading' })
    setImportError('')
    try {
      const result = await api.eqImportPreview(next.text, next.name ?? undefined)
      setTarget('eq')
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
    ready !== null && !importing && !ready.overBudget && (target === 'eq' || correctionAvailable)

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
          <p className="mr-auto text-[11.5px] text-[var(--nf-color-text-tertiary)]">
            Nothing changes until you press Import.
          </p>
          <Button variant="secondary" onClick={onClose}>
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
        <OnlineSearch
          onChoose={(text, name) =>
            preview({ text, name, size: new TextEncoder().encode(text).length, origin: 'online' })
          }
        />
      )}

      {status.kind === 'idle' && !pasting && (
        <div
          className="mt-4 flex flex-col items-center gap-1.5 rounded-card border-[1.5px] border-dashed border-[color-mix(in_srgb,var(--nf-color-text-primary)_25%,transparent)] bg-[var(--nf-ink-tint)] px-6 py-10 text-center"
          onDragOver={(event) => {
            event.preventDefault()
            // The page behind marks itself as the drop zone otherwise, and never hears of the drop.
            event.stopPropagation()
          }}
          onDrop={onDrop}
        >
          <Upload
            className="mb-2 h-8 w-8 text-[var(--nf-color-text-secondary)]"
            aria-hidden="true"
          />
          <p className="text-[16px] font-semibold">Drop an EQ file here</p>
          <p className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
            or paste text, or choose a file
          </p>
          <p className="mt-1 text-[11.5px] text-[var(--nf-color-text-tertiary)]">
            Equalizer APO · REW · AutoEQ ParametricEQ · GraphicEQ (Wavelet) · CSV
          </p>
          <div className="mt-5 flex gap-2">
            <Button onClick={() => inputRef.current?.click()}>Choose file…</Button>
            <Button variant="secondary" onClick={() => setPasting(true)}>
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
            className="min-h-[160px] rounded-panel bg-[var(--nf-color-surface-sunken)] font-[family-name:var(--nf-font-code)] text-[12px] shadow-[var(--nf-inset-recess)]"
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
            <Button variant="secondary" onClick={reset}>
              Back
            </Button>
          </div>
        </div>
      )}

      {source && status.kind !== 'idle' && (
        <div className="nf-well flex items-center gap-3 px-3.5 py-2.5">
          <FileText className="h-6 w-6 text-[var(--nf-color-text-secondary)]" aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <p className="truncate text-[14px] font-semibold">{source.name ?? 'Pasted text'}</p>
            <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">
              {formatSize(source.size)} · {source.origin}
            </p>
          </div>
          {ready && (
            <span className="nf-badge" data-tone="live" data-testid="eq-import-format">
              <span className="nf-badge-dot" aria-hidden="true" />
              Detected: {ready.formatLabel}
            </span>
          )}
        </div>
      )}

      {status.kind === 'loading' && (
        <p role="status" className="mt-4 text-[12.5px] text-[var(--nf-color-text-secondary)]">
          Reading the file…
        </p>
      )}

      {status.kind === 'error' && (
        <div role="alert" data-testid="eq-import-error" className="nf-note mt-4" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          <div className="flex-1">
            <p className="nf-note-title">Could not import this file</p>
            <p className="mt-0.5 text-[12px]">
              {status.line !== undefined && `Line ${status.line}: `}
              {status.message}
            </p>
            <Button className="mt-2.5" size="sm" variant="secondary" onClick={reset}>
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
        <p role="alert" className="nf-note mt-3" data-tone="danger">
          <CircleAlert aria-hidden="true" />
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
  const graphic = preview.pointCount > 0
  // Our own export lists its graphic bands as filters; they go back to the sliders.
  const graphicBands = graphic
    ? []
    : preview.eq.graphic.bandsDb.flatMap((gainDb, index) =>
        gainDb ? [{ ...defaultBand(), frequencyHz: GRAPHIC_FREQUENCIES[index], gainDb }] : [],
      )
  const bands = [...graphicBands, ...preview.eq.parametric.bands]
  const filtersImported = preview.filterCount
  return (
    <div className="mt-4 flex flex-col gap-4" data-testid="eq-import-preview">
      {preview.overBudget && (
        <div
          role="alert"
          data-testid="eq-import-over-budget"
          className="nf-note"
          data-tone="danger"
        >
          <CircleAlert aria-hidden="true" />
          <p>
            This file has {preview.filterCount} filters; Neutrafi holds {preview.maxFilters}.
            Nothing can be imported as it is. Remove {preview.filterCount - preview.maxFilters}{' '}
            {preview.filterCount - preview.maxFilters === 1 ? 'filter' : 'filters'} from the file,
            then import it again.
          </p>
        </div>
      )}

      <div className="grid gap-4 md:grid-cols-[minmax(0,1fr)_280px]">
        <div className="flex min-w-0 flex-col gap-3">
          <div className="nf-well px-3 pb-2 pt-2.5">
            <p className="mb-1 text-[11.5px] font-bold text-[var(--nf-color-text-tertiary)]">
              Preview
            </p>
            <ResponseCurve
              {...responseCurves(preview.eq)}
              height={150}
              compact
              showLegend={false}
              fill="zero"
              ariaLabel="Preview of the imported EQ"
            />
          </div>
          {bands.length > 0 && (
            <table
              className="w-full border-separate border-spacing-0 text-[12px] tabular-nums"
              aria-label="Filters"
            >
              <thead className="text-left text-[11px] text-[var(--nf-color-text-tertiary)]">
                <tr>
                  <th className="py-1.5 pl-2 font-bold">#</th>
                  <th className="font-bold">Type</th>
                  <th className="font-bold">Frequency</th>
                  <th className="font-bold">Gain</th>
                  <th className="font-bold">Q</th>
                  <th className="font-bold">
                    <span className="sr-only">State</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {bands.map((band, index) => {
                  const over = index >= preview.maxFilters
                  const notes = [
                    index < graphicBands.length ? 'graphic band' : '',
                    band.enabled ? '' : 'off',
                    band.channel === 'both' ? '' : band.channel,
                    over ? 'over budget' : '',
                  ]
                    .filter(Boolean)
                    .join(' · ')
                  return (
                    <tr
                      key={index}
                      className={cn(
                        // Zebra rows with rounded ends, as in the design's preview table.
                        index % 2 === 0 &&
                          'bg-[var(--nf-ink-tint)] [&>td:first-child]:rounded-l-[8px] [&>td:last-child]:rounded-r-[8px]',
                        over && 'text-[var(--nf-color-feedback-danger)]',
                      )}
                    >
                      <td className="py-1.5 pl-2 text-[var(--nf-color-text-tertiary)]">
                        {index + 1}
                      </td>
                      <td className="font-semibold">
                        {FILTER_TYPES.find((type) => type.value === band.kind)?.label ?? band.kind}
                      </td>
                      <td>{formatFrequency(band.frequencyHz)}</td>
                      <td>{usesGain(band.kind) ? `${signedDb(band.gainDb)} dB` : '—'}</td>
                      <td>{band.q.toFixed(2)}</td>
                      <td className="pr-2 text-[11px] text-[var(--nf-color-text-tertiary)]">
                        {notes ||
                          (!over && (
                            <CircleCheck
                              className="h-3.5 w-3.5 text-[var(--nf-color-feedback-live)]"
                              aria-hidden="true"
                            />
                          ))}
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          )}
          {graphic && (
            <p className="text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
              {preview.pointCount} points of a curve. Ten bands play it, exact at their own
              frequencies: as EQ up to ±12 dB, as a correction up to ±20 dB.
            </p>
          )}
        </div>

        <div className="flex flex-col gap-3">
          <fieldset className="flex flex-col gap-2">
            <legend className="nf-group-label mb-1.5">Apply as</legend>
            {TARGETS.map((option) => {
              const disabled =
                preview.overBudget || (option.id !== 'eq' && preview.correction === null)
              return (
                <label
                  key={option.id}
                  className={cn(
                    'nf-well flex cursor-pointer gap-2.5 p-3',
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
                    className="mt-0.5 h-4 w-4 shrink-0 accent-[var(--accent)]"
                  />
                  <span>
                    <span className="block text-[13px] font-semibold">{option.title}</span>
                    <span className="mt-0.5 block text-[11.5px] leading-[15px] text-[var(--nf-color-text-tertiary)]">
                      {option.detail}
                    </span>
                    {option.id !== 'eq' && preview.correctionError && (
                      <span className="mt-1 block text-[11.5px] leading-[15px] text-[var(--nf-color-feedback-danger)]">
                        Not available: {preview.correctionError}
                      </span>
                    )}
                  </span>
                </label>
              )
            })}
          </fieldset>

          {target === 'eq' ? (
            <div className="flex flex-col gap-2 text-[12.5px]">
              <p className="font-medium">
                Preamp from file {minus(formatDb(preview.eq.preampDb))} dB
              </p>
              <label className="flex items-center justify-between gap-2 text-[var(--nf-color-text-secondary)]">
                Auto preamp
                <Switch
                  checked={autoPreamp}
                  onCheckedChange={onAutoPreamp}
                  aria-label="Auto preamp"
                />
              </label>
              {autoPreamp && (
                <p className="text-[11.5px] leading-[15px] text-[var(--nf-color-text-tertiary)]">
                  Preamp will be {minus(formatDb(suggestedPreamp(preview.eq)))} dB so boosts cannot
                  clip.
                </p>
              )}
            </div>
          ) : (
            <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">
              Correction headroom is set automatically.
            </p>
          )}
        </div>
      </div>

      {preview.skipped.length > 0 && (
        <div role="status" data-testid="eq-import-skipped" className="nf-note" data-tone="warning">
          <TriangleAlert aria-hidden="true" />
          <div>
            <p className="nf-note-title">
              {preview.skipped.length} {preview.skipped.length === 1 ? 'line' : 'lines'} skipped,{' '}
              {filtersImported} {filtersImported === 1 ? 'filter' : 'filters'} imported
            </p>
            <ul className="mt-1 font-[family-name:var(--nf-font-code)] text-[11.5px] text-[var(--nf-color-text-secondary)]">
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
