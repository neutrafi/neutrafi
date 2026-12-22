import { useEffect, useRef, useState, type ChangeEvent, type DragEvent } from 'react'
import { save } from '@tauri-apps/plugin-dialog'
import { AlertTriangle, ArrowLeft, Check, FileAudio, Info, Upload } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { ResponseCurve } from '@/components/ResponseCurve'
import { useOutputView } from '@/hooks/useOutputView'
import { DEFAULT_ROOM_TARGET } from '@/lib/roomTargets'
import { DEFAULT_TARGET_VALUES, targetParams } from '@/lib/target'
import { strengthCaps } from '@/lib/strength'
import { ApiError, isTauri, profileActivate, profileExport, profileGet } from '@/lib/api'
import {
  roomDesign,
  roomExportCamillaFile,
  roomExportWavFile,
  roomImportIrFile,
  roomSaveProfile,
  type RoomAnalysis,
  type RoomDesignResult,
} from '@/lib/roomApi'
import { parseIrFile, type IrSummary } from '@/pages/calibrate/irImport'
import type { Profile } from '@/types'

const CHANNELS = ['L+R', 'L', 'R'] as const
const RATES = [48000, 44100, 96000] as const
type Channels = (typeof CHANNELS)[number]
type FileKind = 'measurement' | 'correction'
type ExportFormat = 'json' | 'camilla' | 'wav'

interface Designed {
  analysis: RoomAnalysis
  fileKind: FileKind
  channels: Channels
  /** Null when the design failed. */
  design: RoomDesignResult | null
}

function channelSelection(channel: Channels): 'both' | 'left' | 'right' {
  if (channel === 'L') return 'left'
  if (channel === 'R') return 'right'
  return 'both'
}

function profileNameFor(fileName: string): string {
  const stem = fileName.replace(/\.[^.]+$/, '').trim()
  return stem || fileName
}

function messageOf(error: unknown): string {
  if (error instanceof ApiError) {
    return `${error.line ? `Line ${error.line}: ` : ''}${error.message}`
  }
  return String(error)
}

function downloadFile(name: string, mime: string, data: BlobPart): void {
  if (typeof URL.createObjectURL !== 'function') return
  const url = URL.createObjectURL(new Blob([data], { type: mime }))
  const link = document.createElement('a')
  link.href = url
  link.download = name
  link.click()
  URL.revokeObjectURL(url)
}

/** S-CAL-IR-IMPORT -- import a WAV or REW file as a measurement or correction. */
export function IrImportPage({ onBack }: { onBack: () => void }) {
  const [summary, setSummary] = useState<IrSummary | null>(null)
  const [errors, setErrors] = useState<string[]>([])
  const [fileKind, setFileKind] = useState<FileKind>('measurement')
  const [channels, setChannels] = useState<Channels>('L+R')
  const [exportRate, setExportRate] = useState<number>(48000)
  const [exportFormat, setExportFormat] = useState<ExportFormat>('json')
  const [saved, setSaved] = useState<string | null>(null)
  const [analysis, setAnalysis] = useState<RoomAnalysis | null>(null)
  const [designed, setDesigned] = useState<Designed | null>(null)
  const [busy, setBusy] = useState(false)
  const [saving, setSaving] = useState(false)
  const [savedProfile, setSavedProfile] = useState<Profile | null>(null)
  const [using, setUsing] = useState(false)
  const { shown } = useOutputView()
  const output = shown?.id || null
  /** The output that got the correction with Use now. */
  const [usedOn, setUsedOn] = useState<{ output: string | null } | null>(null)
  const inUse = usedOn !== null && usedOn.output === output
  const [exporting, setExporting] = useState(false)
  const [dragging, setDragging] = useState(false)
  const inputRef = useRef<HTMLInputElement>(null)

  const latestFile = useRef<File | null>(null)

  // Only the design of the choices on screen counts. One that was asked for
  // earlier can finish later.
  const current =
    designed?.analysis === analysis &&
    designed?.fileKind === fileKind &&
    designed?.channels === channels
      ? designed
      : null
  const design = current?.design ?? null
  const designing = analysis !== null && current === null

  useEffect(() => {
    if (!analysis) return
    let replaced = false
    const finish = (result: RoomDesignResult | null, problems: string[]) => {
      if (replaced) return
      setDesigned({ analysis, fileKind, channels, design: result })
      setErrors(problems)
    }
    roomDesign({
      analysisId: analysis.irAvailable ? analysis.analysisId : undefined,
      magnitude: analysis.irAvailable ? undefined : analysis.magnitude,
      target: targetParams(DEFAULT_TARGET_VALUES),
      caps: strengthCaps('normal', 'calibrated'),
      correctLevel: false,
      alignArrival: false,
      roomTarget: fileKind === 'measurement' ? DEFAULT_ROOM_TARGET : undefined,
      fitMagnitude: fileKind === 'correction',
      channelSelection: channelSelection(channels),
    }).then(
      (result) => finish(result, []),
      (error: unknown) => finish(null, [messageOf(error)]),
    )
    return () => {
      replaced = true
    }
  }, [analysis, fileKind, channels])

  const forgetSaved = () => {
    setSaved(null)
    setSavedProfile(null)
    setUsedOn(null)
  }

  const handleFile = async (file: File | null | undefined) => {
    if (!file) return
    latestFile.current = file
    forgetSaved()
    setAnalysis(null)
    setErrors([])
    setBusy(true)
    try {
      const result = await parseIrFile(file)
      if (latestFile.current !== file) return
      if (!result.ok) {
        setSummary(null)
        setErrors(result.errors)
        return
      }
      setSummary(result.summary)
      setChannels('L+R')
      setExportRate(result.summary.sampleRate)
      const room = await roomImportIrFile(file)
      if (latestFile.current === file) setAnalysis(room)
    } catch (error) {
      if (latestFile.current === file) setErrors([messageOf(error)])
    } finally {
      if (latestFile.current === file) setBusy(false)
    }
  }

  const chooseFileKind = (next: FileKind) => {
    setFileKind(next)
    forgetSaved()
  }

  const chooseChannels = (next: Channels) => {
    setChannels(next)
    forgetSaved()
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

  const saveCorrection = async () => {
    if (!summary || !analysis || !design) return
    setSaving(true)
    setErrors([])
    try {
      const result = await roomSaveProfile({
        name: profileNameFor(summary.fileName),
        analysis,
        design,
        activate: false,
        allowMissingIr: true,
      })
      setSavedProfile(result.profile)
      setUsedOn(null)
      setSaved(`Saved ${result.profile.name}. It is not active yet; choose Use now to apply it.`)
      window.dispatchEvent(new Event('neutrafi:profiles-changed'))
      setErrors([])
    } catch (error) {
      setSaved(null)
      setErrors([messageOf(error)])
    } finally {
      setSaving(false)
    }
  }

  const activateSaved = async () => {
    if (!savedProfile) return
    setUsing(true)
    try {
      await profileActivate(savedProfile.id, output)
      window.dispatchEvent(new Event('neutrafi:profiles-changed'))
      setUsedOn({ output })
      setSaved(`Now using ${savedProfile.name}${output ? ` on ${shown?.name}` : ''}.`)
      setErrors([])
    } catch (error) {
      setErrors([messageOf(error)])
    } finally {
      setUsing(false)
    }
  }

  const exportCorrection = async () => {
    if (!savedProfile) {
      setErrors(['Save correction first, then export the saved filters.'])
      return
    }
    setExporting(true)
    try {
      const extension = exportFormat === 'json' ? 'json' : exportFormat === 'wav' ? 'wav' : 'yaml'
      const defaultName = `${savedProfile.name}.${extension}`
      const labels = {
        json: { name: 'Neutrafi profile', extensions: ['json'] },
        camilla: { name: 'CamillaDSP YAML', extensions: ['yaml', 'yml'] },
        wav: { name: 'WAV audio', extensions: ['wav'] },
      }
      const filters = [labels[exportFormat]]
      let path: string | null = null
      if (isTauri) {
        const chosen = await save({ defaultPath: defaultName, filters })
        if (!chosen) return
        path = typeof chosen === 'string' ? chosen : null
        if (!path) return
      }
      if (exportFormat === 'json') {
        if (isTauri) await profileExport(savedProfile.id, path!)
        else {
          const profile = await profileGet(savedProfile.id)
          downloadFile(defaultName, 'application/json', `${JSON.stringify(profile, null, 2)}\n`)
        }
      } else {
        if (!isTauri) throw new Error('CamillaDSP and WAV export run in the desktop app.')
        if (exportFormat === 'camilla') await roomExportCamillaFile(savedProfile.id, path!)
        else await roomExportWavFile(savedProfile.id, exportRate, path!)
      }
      setErrors([])
      setSaved(
        `Exported ${exportFormat === 'json' ? 'profile JSON' : exportFormat === 'camilla' ? 'CamillaDSP YAML' : 'WAV'}${path ? ` to ${path}` : ''}.`,
      )
    } catch (error) {
      setErrors([messageOf(error)])
    } finally {
      setExporting(false)
    }
  }

  const fileCurve =
    channels === 'L' && analysis?.channels?.left
      ? analysis.channels.left.magnitude
      : channels === 'R' && analysis?.channels?.right
        ? analysis.channels.right.magnitude
        : (analysis?.magnitude ?? [])

  const graphTarget = design?.target ?? (fileKind === 'measurement' ? [] : fileCurve)
  const graphResult = fileKind === 'measurement' ? (design?.corrected ?? []) : []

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
            Bring an impulse response or a REW text export measured or made in another app.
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
          Accepts mono or stereo WAV up to 60 seconds and REW two-column text. Files with more than
          two channels, no samples or NaN samples are rejected.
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
              ? ` · ${summary.sampleRate} Hz · ${summary.durationS.toFixed(2)} s`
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
            <p className="nf-label text-[11px]">This file is</p>
            <div className="nf-segmented mt-1" role="group" aria-label="This file is">
              <button
                type="button"
                className="nf-segment"
                aria-pressed={fileKind === 'measurement'}
                onClick={() => chooseFileKind('measurement')}
              >
                A room measurement
              </button>
              <button
                type="button"
                className="nf-segment"
                aria-pressed={fileKind === 'correction'}
                onClick={() => chooseFileKind('correction')}
              >
                A finished correction
              </button>
            </div>
            <p className="nf-eyebrow mt-3">Detected</p>
            <h2 id="ir-summary-title" className="mt-1 text-[15px] font-semibold">
              {summary.format === 'wav' ? 'Impulse response' : 'REW text export'}
            </h2>
            <dl className="mt-3 space-y-1.5">
              {[
                ['Format', summary.format === 'wav' ? 'Mono/stereo WAV' : 'REW text'],
                ['Channels', summary.channels === 1 ? 'Mono' : 'Stereo'],
                ['Sample rate', `${summary.sampleRate} Hz`],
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
                    onClick={() => chooseChannels(option)}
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
                Export rate
              </label>
              <div className="mt-1 flex items-center gap-2">
                <select
                  id="ir-rate"
                  className="nf-select h-8"
                  value={exportRate}
                  onChange={(event) => setExportRate(Number(event.target.value))}
                >
                  {Array.from(new Set([...RATES, summary.sampleRate]))
                    .toSorted((left, right) => right - left)
                    .map((option) => (
                      <option key={option} value={option}>
                        {option / 1000} kHz
                      </option>
                    ))}
                </select>
              </div>
            </div>
          </section>

          <section className="nf-card p-5" aria-labelledby="ir-preview-title">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <div>
                <p className="nf-eyebrow">Preview</p>
                <h2 id="ir-preview-title" className="mt-1 text-[15px] font-semibold">
                  {fileKind === 'measurement' ? 'Correction curve' : 'Finished correction'}
                </h2>
              </div>
              <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
                {channels} · {summary.sampleRate} Hz
              </span>
            </div>
            {analysis && fileKind === 'measurement' && (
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
            {(designing || busy) && (
              <p className="mt-3 font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
                {fileKind === 'measurement' ? 'Designing correction…' : 'Fitting correction…'}
              </p>
            )}
            {design && fileKind === 'correction' && (
              <p
                className="nf-notice mt-3 px-3.5 py-2.5 text-[11px] leading-4"
                data-testid="ir-fit-error"
              >
                Largest difference {Number(design.fitMaxErrorDb ?? 0).toFixed(2)} dB between 20 Hz
                and 10 kHz. Only the tone is taken over from the file, not the phase.
              </p>
            )}
            <div className="mt-3">
              <ResponseCurve
                measured={fileCurve}
                target={graphTarget}
                response={graphResult}
                height={228}
                showLegend={false}
                ariaLabel={
                  fileKind === 'measurement'
                    ? 'Measured room response and corrected result'
                    : 'Imported correction and fitted target'
                }
              />
            </div>
            <p className="nf-notice mt-3 flex items-start gap-2 px-3.5 py-2.5 text-[11px] leading-4">
              <Info className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              Save correction makes a normal correction Profile named after the file. It is not
              active until you choose Use now, and it works live wherever Correction works.
            </p>
            <div className="mt-3 flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                onClick={() => void saveCorrection()}
                disabled={!design || saving || designing || busy}
              >
                <Check className="h-3.5 w-3.5" aria-hidden="true" />
                {saving ? 'Saving…' : 'Save correction'}
              </Button>
              {savedProfile && (
                <Button
                  size="sm"
                  variant="secondary"
                  onClick={() => void activateSaved()}
                  disabled={using || inUse}
                >
                  {inUse ? 'In use' : using ? 'Switching…' : 'Use now'}
                </Button>
              )}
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
            <div className="mt-4 border-t border-[var(--nf-color-border-subtle)] pt-3">
              <label className="nf-label text-[11px]" htmlFor="ir-export-format">
                Export
              </label>
              <div className="mt-1 flex flex-wrap items-center gap-2">
                <select
                  id="ir-export-format"
                  className="nf-select h-8"
                  value={exportFormat}
                  onChange={(event) => setExportFormat(event.target.value as ExportFormat)}
                >
                  <option value="json">Profile JSON</option>
                  <option value="camilla">CamillaDSP YAML</option>
                  <option value="wav">WAV impulse</option>
                </select>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => void exportCorrection()}
                  disabled={!savedProfile || exporting}
                >
                  {exporting ? 'Exporting…' : 'Export'}
                </Button>
              </div>
              {!savedProfile && (
                <p className="nf-meta mt-1.5 leading-4">Save the correction to export it.</p>
              )}
              {exportFormat === 'wav' && (
                <p className="nf-meta mt-1.5 leading-4">
                  WAV is 32-bit float, computed from the saved filters at the export rate (
                  {exportRate} Hz).
                </p>
              )}
            </div>
          </section>
        </div>
      )}
    </div>
  )
}
