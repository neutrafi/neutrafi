import { useRef, useState } from 'react'
import { ArrowLeft } from 'lucide-react'
import { ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { ApiError } from '@/lib/api'
import * as api from '@/lib/api'
import {
  correctionFrequencyRange,
  correctionKindLabel,
  correctionPreviewPoints,
} from '@/lib/headphone'
import { useHeadphoneProfiles } from '@/pages/calibrate/useHeadphoneProfiles'
import type { HeadphoneCorrection, Profile } from '@/types'

interface ImportErrorRow {
  code: string
  message: string
  line?: number
}

interface HeadphonesRouteProps {
  onBack: () => void
  onSaveAsProfile: (correction: HeadphoneCorrection) => Promise<Profile>
  onMakeActive: (profile: Profile) => Promise<void>
  activeProfileId: string | null
}

function toImportErrors(error: unknown): ImportErrorRow[] {
  if (error instanceof ApiError) {
    return [{ code: error.code, message: error.message, line: error.line }]
  }
  return [
    {
      code: 'error',
      message: error instanceof Error ? error.message : String(error),
    },
  ]
}

async function readFileText(file: File): Promise<string> {
  if (typeof file.text === 'function') return file.text()
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onerror = () => reject(reader.error ?? new Error('Could not read the file'))
    reader.onload = () => resolve(String(reader.result ?? ''))
    reader.readAsText(file)
  })
}

function fileStem(name: string): string {
  return name.replace(/\.[^.]+$/, '')
}

/**
 * `/calibrate/headphones` — W8-2's real import flow, reached from the hub's
 * Headphones card. Files are parsed, previewed and validated locally, then
 * saved to the profile store through `onSaveAsProfile`.
 */
export function HeadphonesRoute({
  onBack,
  onSaveAsProfile,
  onMakeActive,
  activeProfileId,
}: HeadphonesRouteProps) {
  const inputRef = useRef<HTMLInputElement>(null)
  const [modelName, setModelName] = useState('')
  const [fileName, setFileName] = useState('')
  const [correction, setCorrection] = useState<HeadphoneCorrection | null>(null)
  const [errors, setErrors] = useState<ImportErrorRow[]>([])
  const [busy, setBusy] = useState(false)
  const [savedProfile, setSavedProfile] = useState<Profile | null>(null)
  const [revision, setRevision] = useState(0)
  const savedCorrections = useHeadphoneProfiles(revision)
  const isActive = savedProfile !== null && activeProfileId === savedProfile.id

  const importFile = async (file: File) => {
    setFileName(file.name)
    setCorrection(null)
    setErrors([])
    setSavedProfile(null)
    setBusy(true)
    try {
      const text = await readFileText(file)
      const requestedName = modelName.trim() || fileStem(file.name)
      if (!modelName.trim()) setModelName(requestedName)
      const imported = await api.headphoneImportText(text, requestedName)
      setCorrection(imported)
    } catch (error) {
      setErrors(toImportErrors(error))
    } finally {
      setBusy(false)
    }
  }

  const makeActive = async () => {
    if (!savedProfile) return
    setBusy(true)
    try {
      await onMakeActive(savedProfile)
    } catch (error) {
      setErrors(toImportErrors(error))
    } finally {
      setBusy(false)
    }
  }

  const saveProfile = async () => {
    if (!correction) return
    setBusy(true)
    setErrors([])
    try {
      const profile = await onSaveAsProfile({
        ...correction,
        modelName: modelName.trim() || correction.modelName,
        source: fileName || correction.source,
      })
      setSavedProfile(profile)
      setRevision((value) => value + 1)
    } catch (error) {
      setErrors(toImportErrors(error))
    } finally {
      setBusy(false)
    }
  }

  const previewPoints = correction ? correctionPreviewPoints(correction) : []

  return (
    <div className="nf-page">
      <Button variant="secondary" size="sm" onClick={onBack}>
        <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
        Calibrate
      </Button>
      <div className="mt-2">
        <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Headphones</h1>
        <p className="mt-1 max-w-[76ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
          Import a correction file you downloaded. Neutrafi has no headphone profiles built in; the
          file is read, previewed and saved as a profile on this computer.
        </p>
      </div>

      <div className="mt-5 grid gap-4 lg:grid-cols-[minmax(0,1fr)_360px]">
        <section className="nf-card p-5" aria-labelledby="headphone-import-title">
          <p className="nf-eyebrow text-[var(--nf-accent-ink)]">Headphones</p>
          <h2 id="headphone-import-title" className="mt-1 text-[17px] font-semibold">
            Import a correction file
          </h2>
          <p className="mt-1 max-w-[68ch] text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
            Use an AutoEQ ParametricEQ or GraphicEQ file, or a two-column frequency/gain text file
            you obtained yourself. Nothing is fetched or uploaded.
          </p>

          <div className="mt-4 flex flex-wrap items-end gap-3">
            <div className="min-w-[220px] flex-1">
              <label
                htmlFor="headphone-model"
                className="text-[11px] font-medium text-[var(--nf-color-text-primary)]"
              >
                Model name
              </label>
              <Input
                id="headphone-model"
                className="mt-1.5"
                placeholder="My HD 600"
                value={modelName}
                onChange={(event) => {
                  setModelName(event.target.value)
                  setSavedProfile(null)
                }}
              />
            </div>
            <input
              ref={inputRef}
              type="file"
              accept=".txt,.csv,text/plain,text/csv"
              className="sr-only"
              aria-label="Headphone correction file"
              data-testid="headphone-file"
              onChange={(event) => {
                const file = event.target.files?.[0]
                if (file) void importFile(file)
                event.target.value = ''
              }}
            />
            <Button
              type="button"
              onClick={() => inputRef.current?.click()}
              disabled={busy}
              data-testid="import-headphone-button"
            >
              Import headphone file
            </Button>
          </div>

          {fileName && (
            <p className="mt-2 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
              Selected {fileName}
            </p>
          )}

          {errors.length > 0 && (
            <div
              role="alert"
              aria-label="Import errors"
              data-testid="import-errors"
              data-tone="danger"
              className="nf-notice mt-4 p-3.5"
            >
              <p className="text-[12px] font-semibold text-[var(--nf-color-feedback-danger)]">
                Could not import this file
              </p>
              <ul className="mt-1.5 space-y-1">
                {errors.map((error, index) => (
                  <li
                    key={`${error.code}-${error.line ?? index}-${index}`}
                    className="font-mono text-[11px] leading-4"
                  >
                    {error.line !== undefined ? `Line ${error.line}: ` : ''}
                    {error.message}
                  </li>
                ))}
              </ul>
            </div>
          )}

          {correction && (
            <div className="mt-4" data-testid="import-preview">
              <dl className="grid gap-x-4 gap-y-1 text-[11px] sm:grid-cols-2">
                {[
                  ['Model', correction.modelName],
                  ['Format', correctionKindLabel(correction)],
                  ['Range', correctionFrequencyRange(correction)],
                  ['Preamp', `${correction.preampDb.toFixed(1)} dB`],
                  ['SHA-256', `${correction.fileSha256.slice(0, 16)}…`],
                ].map(([label, value]) => (
                  <div key={label} className="flex items-baseline justify-between gap-2">
                    <dt className="text-[var(--nf-color-text-secondary)]">{label}</dt>
                    <dd className="truncate font-mono text-[11px] tabular-nums text-foreground">
                      {value}
                    </dd>
                  </div>
                ))}
              </dl>

              <div className="mt-3">
                <ResponseCurve
                  response={previewPoints}
                  height={220}
                  showLegend={false}
                  ariaLabel="Imported headphone correction"
                />
              </div>
              {correction.kind !== 'parametric' && (
                <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                  {correction.points.length} points of a curve. Ten bands play it, exact at their
                  own frequencies, up to ±20 dB.
                </p>
              )}

              <div className="mt-3 flex flex-wrap items-center gap-2">
                <Button type="button" onClick={() => void saveProfile()} disabled={busy}>
                  {busy ? 'Saving…' : 'Save as profile'}
                </Button>
                {savedProfile && (
                  <span
                    role="status"
                    data-testid="import-saved"
                    className="font-mono text-[11px] text-[var(--nf-color-feedback-live)]"
                  >
                    Saved {savedProfile.name}.
                  </span>
                )}
                {savedProfile && !isActive && (
                  <Button
                    type="button"
                    variant="secondary"
                    onClick={() => void makeActive()}
                    disabled={busy}
                  >
                    Make active
                  </Button>
                )}
                {isActive && (
                  <span
                    role="status"
                    className="font-mono text-[11px] text-[var(--nf-color-feedback-live)]"
                  >
                    {savedProfile.name} is the active profile.
                  </span>
                )}
              </div>
            </div>
          )}
        </section>

        <div className="flex flex-col gap-4">
          <section
            className="nf-card p-5"
            aria-labelledby="headphone-saved-title"
            data-testid="headphone-saved"
          >
            <p className="nf-eyebrow">Saved</p>
            <h2 id="headphone-saved-title" className="mt-1 text-[15px] font-semibold">
              Your headphone corrections
            </h2>
            {savedCorrections === null ? (
              <p className="mt-2 text-[11px] text-[var(--nf-color-text-tertiary)]">Loading…</p>
            ) : savedCorrections.length === 0 ? (
              <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                None yet. Import a file and save it as a profile.
              </p>
            ) : (
              <ul className="mt-2 divide-y divide-[var(--nf-color-border-subtle)]">
                {savedCorrections.map((profile) => (
                  <li key={profile.id} className="py-2" data-testid="headphone-saved-item">
                    <p className="text-[13px] font-medium">{profile.name}</p>
                    <p className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
                      {profile.meta}
                    </p>
                  </li>
                ))}
              </ul>
            )}
          </section>
          <aside className="nf-card p-5" aria-labelledby="headphone-rules-title">
            <p className="nf-eyebrow">Import rules</p>
            <h2 id="headphone-rules-title" className="mt-1 text-[15px] font-semibold">
              What Neutrafi accepts
            </h2>
            <ul className="mt-3 space-y-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
              <li>
                AutoEQ ParametricEQ or GraphicEQ files, a text file of frequency and gain, or a
                measurement of the headphone with a raw column.
              </li>
              <li>Boost is limited to +20 dB and cut to −20 dB.</li>
              <li>A bad line is reported with its line number.</li>
            </ul>
            <details className="mt-3">
              <summary className="cursor-pointer select-none text-[11px] font-medium text-[var(--nf-accent-ink)] hover:underline">
                Details
              </summary>
              <ul className="mt-2 space-y-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                <li>
                  ParametricEQ needs a Preamp line (a fixed gain set before the filters) and PK
                  (peak), LSC (low shelf) or HSC (high shelf) filters.
                </li>
                <li>
                  GraphicEQ files and tables are curves. Neutrafi keeps every point, and ten bands
                  play the curve, exact at their own frequencies.
                </li>
                <li>
                  A gain table is used as it is. A raw table is a measurement: Neutrafi makes the
                  correction from it, with up to +6 dB of boost.
                </li>
                <li>Duplicate or out-of-order frequencies are rejected.</li>
              </ul>
              <p className="mt-3 border-t border-[var(--nf-color-border-subtle)] pt-3 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Your file stays on this machine. Licence and attribution for the data are your
                responsibility; Neutrafi keeps a SHA-256 fingerprint of the file and does not ship
                headphone curves.
              </p>
            </details>
          </aside>
        </div>
      </div>
    </div>
  )
}
