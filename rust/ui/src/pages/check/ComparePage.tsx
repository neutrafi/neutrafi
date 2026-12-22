import { useState } from 'react'
import { AlertTriangle, ArrowLeft, Check, CircleAlert } from 'lucide-react'
import { CorrectionControls } from '@/components/CorrectionControls'
import { Button } from '@/components/ui/button'
import { NumberInput } from '@/components/ui/number-input'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { useCheck } from '@/hooks/useCheck'
import { useCorrectionOnlyBypass } from '@/hooks/useCorrection'
import {
  DEFAULT_COMPARE_SETTINGS,
  MIN_CHECK_OFFSET_DB,
  buildCompareReport,
  compareCheckSettings,
  type CompareSettings,
} from '@/lib/check'
import { CheckLiveNote } from '@/pages/check/CheckLiveNote'
import { readPref, writePref } from '@/lib/uiPrefs'
import { cn } from '@/lib/utils'

/** The compare note survives leaving the screen; it is never sent or saved in a profile. */
export const COMPARE_NOTE_KEY = 'neutrafi.check.compareNote.v1'

/** S-CHK-COMPARE — temporary mono, solo, reference level and Correction A/B. */
export function ComparePage({ onBack }: { onBack: () => void }) {
  const check = useCheck()
  useCorrectionOnlyBypass()
  const [referenceDb, setReferenceDb] = useState(DEFAULT_COMPARE_SETTINGS.referenceDb)
  const [note, setNote] = useState(() => {
    const saved = readPref<unknown>(COMPARE_NOTE_KEY, '')
    return typeof saved === 'string' ? saved : ''
  })
  const [report, setReport] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)

  // The stage is the source of truth, so a stop elsewhere resets the controls.
  const { mix, offsetDb } = check.settings
  const settings: CompareSettings = {
    mono: mix === 'mono',
    solo: mix === 'left' || mix === 'right' ? mix : 'both',
    referenceLevel: offsetDb !== 0,
    referenceDb,
    note,
  }

  const update = (patch: Partial<CompareSettings>) => {
    setReport(null)
    check.set(compareCheckSettings({ ...settings, ...patch })).then(
      () => setError(null),
      (cause: unknown) => setError(cause instanceof Error ? cause.message : String(cause)),
    )
  }

  const soloLabel = settings.solo === 'both' ? 'Both' : settings.solo === 'left' ? 'Left' : 'Right'
  const mixLabel = settings.mono
    ? 'Mono'
    : settings.solo === 'both'
      ? 'Stereo'
      : `${soloLabel} only`

  return (
    <div className="nf-page">
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="ghost" size="sm" onClick={onBack}>
          <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
          Check
        </Button>
      </div>

      <h1 className="mt-2 text-[28px] font-semibold leading-9 tracking-[-0.03em]">Compare</h1>
      <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
        Temporary checks for the listening seat. Nothing on this screen is saved into the profile,
        and every check ends when you leave it.
      </p>
      <CheckLiveNote live={check.live} active={check.active} />
      {error && (
        <p role="alert" className="nf-note mt-3" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          {error}
        </p>
      )}

      <div className="mt-4 grid gap-4 lg:grid-cols-[minmax(0,1.3fr)_minmax(0,0.8fr)]">
        {/* Stage controls only while the live chain plays them; CheckLiveNote says why. */}
        {check.live && (
          <section className="nf-card p-5" aria-labelledby="compare-controls-title">
            <p className="nf-eyebrow">Checks</p>
            <h2 id="compare-controls-title" className="mt-1 text-[17px] font-semibold">
              Mono · solo · reference
            </h2>

            <div className="mt-3 grid gap-3 sm:grid-cols-2">
              <div className="nf-well p-3.5">
                <div className="flex items-center justify-between gap-2">
                  <label htmlFor="compare-reference" className="text-[13px] font-semibold">
                    Reference level
                  </label>
                  <Switch
                    id="compare-reference"
                    checked={settings.referenceLevel}
                    onCheckedChange={(value) => update({ referenceLevel: value })}
                  />
                </div>
                <p className="nf-meta mt-1.5 leading-4">
                  {settings.referenceLevel
                    ? `Playing ${Math.abs(referenceDb)} dB below your level · relative, not calibrated SPL`
                    : 'Off · relative only, a fixed cut you can return to'}
                </p>
              </div>
              <div className="nf-well p-3.5">
                <div className="flex items-center justify-between gap-2">
                  <label htmlFor="compare-mono" className="text-[13px] font-semibold">
                    Mono
                  </label>
                  <Switch
                    id="compare-mono"
                    checked={settings.mono}
                    onCheckedChange={(value) => update({ mono: value, solo: 'both' })}
                  />
                </div>
                <p className="nf-meta mt-1.5 leading-4">
                  Temporary; not saved. A profile-level mono stays separate.
                </p>
              </div>
            </div>

            <div className="mt-4">
              <p className="nf-group-label">Solo</p>
              <div
                className="nf-segmented nf-segmented-md mt-2"
                role="group"
                aria-label="Solo channel"
              >
                {(
                  [
                    ['left', 'L'],
                    ['both', 'Both'],
                    ['right', 'R'],
                  ] as const
                ).map(([value, label]) => (
                  <button
                    key={value}
                    type="button"
                    className="nf-segment"
                    aria-pressed={settings.solo === value}
                    onClick={() => update({ solo: value })}
                  >
                    {label}
                  </button>
                ))}
              </div>
              {settings.solo !== 'both' && (
                <p className="nf-note mt-2.5" data-tone="warning">
                  <AlertTriangle aria-hidden="true" />
                  Solo is temporary and plays only the {soloLabel.toLowerCase()} channel, on its own
                  side. This is not a balance change.
                </p>
              )}
              {settings.mono && (
                <p className="nf-note mt-2.5" data-tone="warning">
                  <AlertTriangle aria-hidden="true" />
                  Mono is temporary. It reverts on navigation.
                </p>
              )}
            </div>

            <div className="mt-5 flex flex-wrap items-end gap-x-4 gap-y-2 border-t border-[var(--nf-ink-line)] pt-4">
              <div>
                <label className="nf-group-label" htmlFor="compare-reference-db">
                  Reference cut
                </label>
                <div className="mt-2 flex items-center gap-2">
                  <NumberInput
                    id="compare-reference-db"
                    min={MIN_CHECK_OFFSET_DB}
                    max={-1}
                    step={1}
                    value={referenceDb}
                    onCommit={(value) => {
                      const next = Math.min(-1, Math.max(MIN_CHECK_OFFSET_DB, Math.round(value)))
                      setReferenceDb(next)
                      if (settings.referenceLevel) update({ referenceDb: next })
                    }}
                    className="h-8 w-20 text-center text-[13px] font-semibold tabular-nums"
                  />
                  <span className="text-[12px] text-[var(--nf-color-text-secondary)]">dB</span>
                </div>
              </div>
              <p className="nf-meta max-w-[42ch] leading-4">
                Relative only: Neutrafi has no SPL calibration for this output, so the reference is
                a fixed cut below your current level.
              </p>
            </div>

            <div className="mt-5 border-t border-[var(--nf-ink-line)] pt-4">
              <p className="nf-group-label">Correction A/B</p>
              <CorrectionControls className="mt-2 max-w-[260px]" compact />
              <p className="nf-meta mt-2 leading-4">
                Bypass on this screen takes out the correction only. Your EQ stays on both sides.
              </p>
            </div>
          </section>
        )}

        <section className="nf-card p-5" aria-labelledby="compare-note-title">
          <p className="nf-eyebrow">Report</p>
          <h2 id="compare-note-title" className="mt-1 text-[17px] font-semibold">
            Note
          </h2>
          <label className="sr-only" htmlFor="compare-note">
            Check note
          </label>
          <Textarea
            id="compare-note"
            className="mt-3 min-h-[120px] rounded-panel"
            value={note}
            placeholder="What did you hear? (optional)"
            onChange={(event) => {
              const next = event.target.value
              setNote(next)
              writePref(COMPARE_NOTE_KEY, next)
              setReport(null)
            }}
          />
          <p className="nf-meta mt-1.5 leading-4">
            The report lists these settings and your note only; no audio or track metadata. It stays
            on this screen and is not uploaded.
          </p>
          <Button
            className="mt-4"
            onClick={() => {
              const built = buildCompareReport(settings)
              setReport(`${built.title}\n\n${built.lines.join('\n')}`)
            }}
          >
            <Check className="h-3.5 w-3.5" aria-hidden="true" />
            Build report
          </Button>
          {report && (
            <>
              <p
                role="status"
                className="mt-2.5 text-[12px] font-medium text-[var(--nf-color-feedback-live)]"
              >
                Report ready below · nothing uploaded
              </p>
              <pre
                className={cn(
                  'mt-2 max-h-48 overflow-auto whitespace-pre-wrap rounded-panel bg-[var(--nf-color-surface-sunken)] p-3 font-[family-name:var(--nf-font-code)] text-[11.5px] leading-[17px] text-[var(--nf-color-text-secondary)] shadow-[var(--nf-inset-recess)]',
                )}
                aria-label="Report preview"
              >
                {report}
              </pre>
            </>
          )}
        </section>
      </div>

      {check.live && (
        <div className="mt-4 grid gap-4 sm:grid-cols-2">
          {[
            ['Mix', mixLabel],
            ['Level', offsetDb === 0 ? 'Your level' : `${offsetDb.toFixed(1)} dB`],
          ].map(([label, value]) => (
            <div key={label} className="nf-card px-5 py-3.5">
              <p className="nf-group-label">{label}</p>
              <p className="mt-1 text-[17px] font-semibold tabular-nums">{value}</p>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
