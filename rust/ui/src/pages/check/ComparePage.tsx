import { useState } from 'react'
import { AlertTriangle, ArrowLeft, Check, Volume2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import {
  COMPARE_LEVEL_MATCH_DB,
  COMPARE_PEAK_DBFS,
  DEFAULT_COMPARE_SETTINGS,
  buildCompareReport,
  type CompareSettings,
} from '@/lib/checkMock'
import { cn } from '@/lib/utils'

/** S-CHK-COMPARE — temporary mono, solo, reference level and A/B. */
export function ComparePage({ onBack }: { onBack: () => void }) {
  const [settings, setSettings] = useState<CompareSettings>(DEFAULT_COMPARE_SETTINGS)
  const [correctionOn, setCorrectionOn] = useState(true)
  const [bypassed, setBypassed] = useState(false)
  const [report, setReport] = useState<string | null>(null)
  const [saved, setSaved] = useState(false)

  const update = (patch: Partial<CompareSettings>) => {
    setSettings((current) => ({ ...current, ...patch }))
    setSaved(false)
  }

  const soloLabel = settings.solo === 'both' ? 'Both' : settings.solo === 'left' ? 'Left' : 'Right'
  const soloWarning = settings.solo !== 'both'

  return (
    <div className="nf-page">
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="ghost" size="sm" onClick={onBack}>
          <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
          Check
        </Button>
        <div className="ml-auto flex flex-wrap items-center gap-2">
          <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            Correction
          </span>
          <Switch
            id="compare-correction"
            checked={correctionOn}
            onCheckedChange={setCorrectionOn}
            aria-label="Correction"
          />
          <Button
            variant="secondary"
            size="sm"
            aria-pressed={bypassed}
            disabled={!correctionOn}
            onPointerDown={() => setBypassed(true)}
            onPointerUp={() => setBypassed(false)}
            onPointerLeave={() => setBypassed(false)}
            onKeyDown={(event) => {
              if (event.key === ' ' || event.key === 'Enter') {
                event.preventDefault()
                setBypassed(true)
              }
            }}
            onKeyUp={() => setBypassed(false)}
            data-testid="compare-bypass"
          >
            <Volume2 className="h-3.5 w-3.5" aria-hidden="true" />
            Hold to bypass
          </Button>
          <span className="nf-keycap">Space</span>
        </div>
      </div>

      <h1 className="mt-2 text-[28px] font-semibold leading-9 tracking-[-0.03em]">Compare</h1>
      <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
        Temporary checks for the listening seat. Nothing on this screen is saved into the profile.
      </p>

      {(!correctionOn || bypassed) && (
        <p
          role="status"
          className="mt-3 flex items-center gap-1.5 rounded-field bg-[var(--nf-color-feedback-neutral-surface)] px-2.5 py-2 font-mono text-[10px] text-[var(--nf-color-feedback-neutral)]"
        >
          <Volume2 className="h-3 w-3" aria-hidden="true" />
          {correctionOn ? 'Bypassed · correction still on' : 'Correction off · both paths flat'}
        </p>
      )}

      <div className="mt-4 grid gap-4 lg:grid-cols-[minmax(0,1.3fr)_minmax(0,0.8fr)]">
        <section className="nf-card p-4" aria-labelledby="compare-controls-title">
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <div>
              <p className="nf-eyebrow">Checks</p>
              <h2 id="compare-controls-title" className="mt-1 text-[15px] font-semibold">
                Mono · solo · reference
              </h2>
            </div>
            <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              level match ✓ {COMPARE_LEVEL_MATCH_DB.toFixed(1)} dB · peak{' '}
              {COMPARE_PEAK_DBFS.toFixed(1)} dBFS
            </span>
          </div>

          <div className="mt-3 grid gap-3 sm:grid-cols-2">
            <div className="rounded-field border border-[var(--nf-color-border-subtle)] p-3">
              <div className="flex items-center justify-between gap-2">
                <label htmlFor="compare-reference" className="text-[11px] font-medium">
                  Reference level
                </label>
                <Switch
                  id="compare-reference"
                  checked={settings.referenceLevel}
                  onCheckedChange={(value) => update({ referenceLevel: value })}
                />
              </div>
              <p className="mt-1 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                {settings.referenceLevel
                  ? `${settings.referenceSpl} dB SPL target · output supports SPL`
                  : 'Off · relative only, fixed gain'}
              </p>
            </div>
            <div className="rounded-field border border-[var(--nf-color-border-subtle)] p-3">
              <div className="flex items-center justify-between gap-2">
                <label htmlFor="compare-mono" className="text-[11px] font-medium">
                  Mono
                </label>
                <Switch
                  id="compare-mono"
                  checked={settings.mono}
                  onCheckedChange={(value) => update({ mono: value })}
                />
              </div>
              <p className="mt-1 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Temporary; not saved. A profile-level mono stays separate.
              </p>
            </div>
          </div>

          <div className="mt-3">
            <p className="nf-label text-[11px]">Solo</p>
            <div className="nf-segmented mt-1" role="group" aria-label="Solo channel">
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
            {soloWarning && (
              <p className="mt-2 flex items-start gap-1.5 rounded-field bg-[var(--nf-color-feedback-warning-surface)] px-2.5 py-2 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]">
                <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                Solo is temporary and hard-pans {soloLabel.toLowerCase()}. This is not a balance
                change.
              </p>
            )}
            {settings.mono && (
              <p className="mt-2 flex items-start gap-1.5 rounded-field bg-[var(--nf-color-feedback-warning-surface)] px-2.5 py-2 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]">
                <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                Mono is temporary. It reverts on navigation.
              </p>
            )}
          </div>

          <div className="mt-4 flex flex-wrap items-end gap-2 border-t border-[var(--nf-color-border-subtle)] pt-3">
            <div>
              <label className="nf-label text-[11px]" htmlFor="compare-spl">
                Reference SPL
              </label>
              <div className="mt-1 flex items-center gap-2">
                <Input
                  id="compare-spl"
                  type="number"
                  min={60}
                  max={100}
                  value={settings.referenceSpl}
                  onChange={(event) => update({ referenceSpl: Number(event.target.value) || 85 })}
                  className="h-8 w-20 font-mono text-[11px]"
                />
                <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                  dB SPL
                </span>
                <Button variant="secondary" size="sm" onClick={() => update({})}>
                  Set
                </Button>
              </div>
            </div>
            <p className="max-w-[38ch] text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Calibrates only when the output supports SPL. Without SPL data the control reads
              “Relative only” and adjusts by a fixed gain.
            </p>
          </div>
        </section>

        <section className="nf-card p-4" aria-labelledby="compare-note-title">
          <p className="nf-eyebrow">Report</p>
          <h2 id="compare-note-title" className="mt-1 text-[15px] font-semibold">
            Note
          </h2>
          <label className="sr-only" htmlFor="compare-note">
            Check note
          </label>
          <Textarea
            id="compare-note"
            className="mt-2"
            value={settings.note}
            placeholder="What did you hear? (optional)"
            onChange={(event) => update({ note: event.target.value })}
          />
          <p className="mt-1 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
            The report writes Markdown + JSON locally. It includes settings and the note only; no
            audio or track metadata.
          </p>
          <Button
            className="mt-3"
            size="sm"
            onClick={() => {
              const built = buildCompareReport(settings)
              setReport(`${built.title}\n\n${built.lines.join('\n')}`)
              setSaved(true)
            }}
          >
            <Check className="h-3.5 w-3.5" aria-hidden="true" />
            Save report
          </Button>
          {saved && (
            <p
              role="status"
              className="mt-2 font-mono text-[10px] text-[var(--nf-color-feedback-live)]"
            >
              Report saved locally · nothing uploaded
            </p>
          )}
          {report && (
            <pre
              className={cn(
                'mt-2 max-h-48 overflow-auto rounded-field bg-[var(--nf-color-surface-sunken)] p-2 font-mono text-[10px] leading-4 text-[var(--nf-color-text-secondary)]',
              )}
              aria-label="Saved report preview"
            >
              {report}
            </pre>
          )}
        </section>
      </div>

      <div className="mt-4 grid gap-4 sm:grid-cols-3">
        {[
          ['Level match', `${COMPARE_LEVEL_MATCH_DB.toFixed(1)} dB`],
          ['Peak', `${COMPARE_PEAK_DBFS.toFixed(1)} dBFS`],
          ['Solo', soloLabel],
        ].map(([label, value]) => (
          <div
            key={label}
            className="rounded-field border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-raised)] px-3 py-2"
          >
            <p className="font-mono text-[10px] uppercase tracking-wide text-[var(--nf-color-text-tertiary)]">
              {label}
            </p>
            <p className="mt-0.5 font-mono text-[13px] tabular-nums">{value}</p>
          </div>
        ))}
      </div>
    </div>
  )
}
