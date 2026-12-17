import { useMemo, useRef, useState, type ChangeEvent, type DragEvent } from 'react'
import { AlertTriangle, ArrowLeft, Check, FileAudio, Info, Upload } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { ResponseCurve } from '@/components/ResponseCurve'
import { mockRoomCurve } from '@/lib/survey'
import { parseIrFile, type IrSummary } from '@/pages/calibrate/irImport'
import { roomImportIrFile, type RoomAnalysis } from '@/lib/roomApi'
import { ApiError, isTauri } from '@/lib/api'

const CHANNELS = ['L+R', 'L', 'R'] as const
const RATES = ['48 kHz', '44.1 kHz', '96 kHz'] as const

/** S-CAL-IR-IMPORT — accept a WAV or REW text file and show a mock summary. */
export function IrImportPage({ onBack }: { onBack: () => void }) {
  const [summary, setSummary] = useState<IrSummary | null>(null)
  const [errors, setErrors] = useState<string[]>([])
  const [channels, setChannels] = useState<(typeof CHANNELS)[number]>('L+R')
  const [rate, setRate] = useState<(typeof RATES)[number]>('48 kHz')
  const [saved, setSaved] = useState<string | null>(null)
  const [analysis, setAnalysis] = useState<RoomAnalysis | null>(null)
  const [busy, setBusy] = useState(false)
  const [dragging, setDragging] = useState(false)
  const inputRef = useRef<HTMLInputElement>(null)

  const preview = useMemo(() => mockRoomCurve('corrected'), [])

  const handleFile = async (file: File | null | undefined) => {
    if (!file) return
    setSaved(null)
    setAnalysis(null)
    setBusy(true)
    const result = await parseIrFile(file)
    if (result.ok) {
      setSummary(result.summary)
      setErrors([])
      if (result.summary.format === 'wav' && result.summary.channels === 1) setChannels('L+R')
    } else {
      setSummary(null)
      setErrors(result.errors)
    }
    try {
      if (!result.ok && !isTauri) return
      const room = await roomImportIrFile(file)
      setAnalysis(room)
      if (isTauri) setErrors([])
    } catch (error) {
      const message =
        error instanceof ApiError
          ? `${error.line ? `Line ${error.line}: ` : ''}${error.message}`
          : String(error)
      setErrors((current) => [...current, message])
    } finally {
      setBusy(false)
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

  return (
    <div className="nf-page">
      <Button variant="secondary" size="sm" onClick={onBack}>
        <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
        Calibrate
      </Button>
      <div className="mt-2 flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">
            Import correction
          </h1>
          <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            Bring an impulse response or a REW text export made elsewhere. This is the escape hatch
            for external correction.
          </p>
        </div>
        <Button size="sm" onClick={() => inputRef.current?.click()}>
          <Upload className="h-3.5 w-3.5" aria-hidden="true" />
          Choose file
        </Button>
        <input
          ref={inputRef}
          type="file"
          accept=".wav,.txt,.csv,audio/wav,text/plain,text/csv"
          className="sr-only"
          aria-label="Choose an impulse response or REW text file"
          onChange={onInput}
          data-testid="ir-file-input"
        />
      </div>

      <div
        onDragOver={(event) => {
          event.preventDefault()
          setDragging(true)
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={onDrop}
        data-selected={dragging}
        className="nf-tile mt-5 flex flex-col items-start gap-2 !border-dashed p-5"
      >
        <div className="flex items-center gap-2">
          <FileAudio className="h-4 w-4 text-[var(--nf-color-text-secondary)]" aria-hidden="true" />
          <p className="text-[13px] font-medium">
            Drop a WAV or REW text export, or{' '}
            <button
              type="button"
              className="text-[var(--nf-accent-ink)] underline-offset-2 hover:underline"
              onClick={() => inputRef.current?.click()}
            >
              choose file
            </button>
          </p>
        </div>
        <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Accepts mono or stereo WAV and REW two-column text. Multi-channel, zero-length and NaN
          files are rejected.
        </p>
        {busy && (
          <p className="font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
            Analysing with nf-room…
          </p>
        )}
        {summary && (
          <p className="font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
            {summary.fileName} · {summary.format === 'wav' ? 'WAV' : 'REW text'}
            {summary.channels === 1 ? ' · mono' : ' · stereo'}
            {summary.format === 'wav'
              ? ` · ${(summary.sampleRate / 1000).toFixed(1)} kHz · ${summary.durationS.toFixed(2)} s`
              : ` · ${summary.points ?? 0} points · ${summary.rangeLabel ?? '—'}`}
          </p>
        )}
      </div>

      {errors.length > 0 && (
        <div role="alert" data-tone="danger" className="nf-notice mt-3 p-3.5">
          <p className="flex items-center gap-1.5 text-[12px] font-semibold text-[var(--nf-color-feedback-danger)]">
            <AlertTriangle className="h-3.5 w-3.5" aria-hidden="true" />
            That file could not be imported
          </p>
          <ul className="mt-1.5 space-y-1 font-mono text-[11px] leading-4">
            {errors.map((error) => (
              <li key={error}>{error}</li>
            ))}
          </ul>
        </div>
      )}

      {summary && (
        <div className="mt-4 grid gap-4 lg:grid-cols-[minmax(0,0.9fr)_minmax(0,1.3fr)]">
          <section className="nf-card p-5" aria-labelledby="ir-summary-title">
            <p className="nf-eyebrow">Detected</p>
            <h2 id="ir-summary-title" className="mt-1 text-[15px] font-semibold">
              {summary.format === 'wav' ? 'Impulse response' : 'REW text export'}
            </h2>
            <dl className="mt-3 space-y-1.5">
              {[
                ['Format', summary.format === 'wav' ? 'Mono/stereo WAV' : 'REW text'],
                ['Channels', summary.channels === 1 ? 'Mono' : 'Stereo'],
                ['Sample rate', `${(summary.sampleRate / 1000).toFixed(1)} kHz`],
                [
                  summary.format === 'wav' ? 'Length' : 'Points',
                  summary.format === 'wav'
                    ? `${summary.durationS.toFixed(2)} s`
                    : `${summary.points ?? 0}`,
                ],
                ['Peak', summary.peakDbfs === null ? '—' : `${summary.peakDbfs.toFixed(1)} dBFS`],
                ['Range', summary.rangeLabel ?? '20 Hz – 20 kHz'],
                ['Bit depth', summary.bitDepth ? `${summary.bitDepth}-bit` : '—'],
              ].map(([label, value]) => (
                <div
                  key={label}
                  className="flex items-baseline justify-between gap-3 border-b border-[var(--nf-color-border-subtle)] pb-1 last:border-b-0"
                >
                  <dt className="text-[11px] text-[var(--nf-color-text-secondary)]">{label}</dt>
                  <dd className="font-mono text-[11px] tabular-nums">{value}</dd>
                </div>
              ))}
            </dl>
            <div className="mt-3">
              <p className="nf-label text-[11px]">Channels</p>
              <div className="nf-segmented mt-1">
                {CHANNELS.map((option) => (
                  <button
                    key={option}
                    type="button"
                    className="nf-segment"
                    aria-pressed={channels === option}
                    onClick={() => setChannels(option)}
                  >
                    {option}
                  </button>
                ))}
              </div>
              {summary.channels === 1 && channels === 'L+R' && (
                <p className="mt-1.5 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  Mono duplicates to L/R with a note.
                </p>
              )}
            </div>
            <div className="mt-2">
              <label className="nf-label text-[11px]" htmlFor="ir-rate">
                Rate
              </label>
              <div className="mt-1 flex items-center gap-2">
                <select
                  id="ir-rate"
                  className="nf-select h-8"
                  value={rate}
                  onChange={(event) => setRate(event.target.value as (typeof RATES)[number])}
                >
                  {RATES.map((option) => (
                    <option key={option}>{option}</option>
                  ))}
                </select>
                <Button variant="secondary" size="sm">
                  Resample
                </Button>
              </div>
              {rate !== '48 kHz' && (
                <p className="mt-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]">
                  Rate mismatch: resample, or keep and re-design. Unknown rates block activation.
                </p>
              )}
            </div>
          </section>

          <section className="nf-card p-5" aria-labelledby="ir-preview-title">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <div>
                <p className="nf-eyebrow">Preview</p>
                <h2 id="ir-preview-title" className="mt-1 text-[15px] font-semibold">
                  Correction curve
                </h2>
              </div>
              <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
                {channels} · {rate}
              </span>
            </div>
            {analysis && (
              <div className="nf-tile mt-3 !rounded-[14px] p-3.5" data-testid="ir-analysis">
                <p className="nf-eyebrow">Room analysis</p>
                <dl className="mt-1.5">
                  {[
                    [
                      'Direct',
                      analysis.directDelayMs === null
                        ? 'unavailable (magnitude only)'
                        : `${analysis.directDelayMs.toFixed(2)} ms`,
                    ],
                    [
                      'Signal vs noise',
                      analysis.snrDb === null ? '—' : `${analysis.snrDb.toFixed(0)} dB`,
                    ],
                    [
                      'RT60',
                      analysis.rt60?.rt60S === null || analysis.rt60?.rt60S === undefined
                        ? '—'
                        : `${analysis.rt60.rt60S.toFixed(2)} s`,
                    ],
                    ['Magnitude', `${analysis.magnitude.length} smoothed points`],
                    ['Source', analysis.source],
                  ].map(([label, value]) => (
                    <div
                      key={label}
                      className="flex items-baseline justify-between gap-3 border-b border-[var(--nf-color-border-subtle)] py-1 last:border-b-0"
                    >
                      <dt className="text-[11px] text-[var(--nf-color-text-secondary)]">{label}</dt>
                      <dd className="font-mono text-[11px] tabular-nums">{value}</dd>
                    </div>
                  ))}
                </dl>
                {analysis.rt60Bands.length > 0 && (
                  <div className="mt-1.5 flex flex-wrap gap-1">
                    {analysis.rt60Bands.map((band) => (
                      <span
                        key={band.centerHz}
                        className="rounded-full bg-[var(--nf-color-surface-sunken)] px-1.5 py-0.5 font-mono text-[11px] text-[var(--nf-color-text-secondary)]"
                      >
                        {band.centerHz} Hz ·{' '}
                        {band.rt60S === null ? '—' : `${band.rt60S.toFixed(2)} s`}
                      </span>
                    ))}
                  </div>
                )}
                {analysis.notes.map((note) => (
                  <p
                    key={note}
                    className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]"
                  >
                    {note}
                  </p>
                ))}
              </div>
            )}
            <div className="mt-3">
              <ResponseCurve
                response={analysis?.magnitude ?? preview}
                height={228}
                showLegend={false}
                ariaLabel={analysis ? 'Measured room response' : 'Imported correction preview'}
              />
            </div>
            <p className="nf-notice mt-3 flex items-start gap-2 px-3.5 py-2.5 text-[11px] leading-4">
              <Info className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              {isTauri
                ? 'The desktop app analyses and saves room profiles on this computer. Applying an imported impulse response live is not available yet.'
                : 'Browser preview shows mock analysis. In the desktop app the same screen calls room_import_ir.'}
            </p>
            <div className="mt-3 flex flex-wrap items-center gap-2">
              <Button size="sm" onClick={() => setSaved(`Correction saved: ${summary.fileName}`)}>
                <Check className="h-3.5 w-3.5" aria-hidden="true" />
                Save correction
              </Button>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => setSaved('CamillaDSP YAML exported locally')}
              >
                Export CamillaDSP
              </Button>
              <Button variant="ghost" size="sm" onClick={() => setSummary(null)}>
                Cancel
              </Button>
            </div>
            {saved && (
              <p
                role="status"
                className="mt-2 font-mono text-[11px] text-[var(--nf-color-feedback-live)]"
              >
                {saved}
              </p>
            )}
          </section>
        </div>
      )}
    </div>
  )
}
