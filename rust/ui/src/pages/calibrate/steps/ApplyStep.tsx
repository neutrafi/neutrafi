import { Panel, KV, ProgressBar, type StepProps } from './shared'
import { useEffect, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import { activePoints, capturedPoints, type VerificationResult } from '@/lib/survey'
import { applyPhase, type ApplyPhase } from '@/lib/applyOutcome'
import { getCorrection, profileActivate, profileList, setCorrection } from '@/lib/api'
import {
  REMINDER_CHOICES,
  profileAgeLabel,
  readReminderMonths,
  reminderLabel,
  writeReminderMonths,
  type ReminderMonths,
} from '@/lib/reminder'

/* ------------------------------------------------------------------ */
/* Step 10 — Apply                                                    */
/* ------------------------------------------------------------------ */

const STATUS_COPY: Record<ApplyPhase, string> = {
  ready: 'Saving turns the correction on and checks it at your seat (about 40 s).',
  saving: 'Saving…',
  checking: 'Checking at your seat…',
  verified: 'Verified. The correction matches the target at your seat.',
  marginal: 'Marginal. It helps, but the seat still differs from the target.',
  failed: 'The check failed at your seat. You can measure again or keep this filter.',
  worse: 'The new filter measured worse than before at your seat.',
}

export function ApplyStep({ state }: StepProps) {
  const design = state.design
  const phase = applyPhase(state)
  /** The profile active before this survey saved, for "Keep previous filter". */
  const previousActiveId = useRef<string | null>(null)
  /**
   * The worse choice binds to one verification result, so a re-run check gets
   * its own verdict and its own choice without resetting anything by hand.
   */
  const [worseChoice, setWorseChoice] = useState<{
    verification: VerificationResult | null
    pick: 'keep' | 'use'
  } | null>(null)
  const [reminderMonths, setReminderMonths] = useState<ReminderMonths>(() => readReminderMonths())
  const micInfo =
    state.draft.micId === 'imported' && state.draft.importedMic ? state.draft.importedMic : null

  useEffect(() => {
    let cancelled = false
    void profileList()
      .then((list) => {
        if (!cancelled) previousActiveId.current = list.activeId
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [])

  // A re-run verification gets its own verdict and its own choice.
  const worsePick =
    worseChoice && worseChoice.verification === state.verification ? worseChoice.pick : null

  const keepPreviousFilter = () => {
    const previousId = previousActiveId.current
    const savedId = state.savedProfile?.profileId
    if (previousId && previousId !== savedId) {
      void profileActivate(previousId).catch(() => undefined)
    } else {
      void getCorrection()
        .then((snapshot) => setCorrection({ ...snapshot.settings, enabled: false }))
        .catch(() => undefined)
    }
    setWorseChoice({ verification: state.verification, pick: 'keep' })
  }

  const rows: Array<[string, string]> = [
    ['Profile', state.draft.name || 'Studio room'],
    ['Output', `${state.draft.setup.output} · 48 kHz`],
    ['Filter', design ? `${design.bands} bands · IIR · ${design.latencyMs.toFixed(1)} ms` : '—'],
    [
      'Target',
      `${state.draft.targetPreset === 'preference' ? 'Preference' : state.draft.targetPreset} · ${state.draft.targetValues.bassDb.toFixed(1)} dB bass`,
    ],
    ['Correction', design ? `${design.amount}% · max +${design.maxBoostDb.toFixed(1)} dB` : '—'],
    ['Safety', design ? `${design.safetyGainDb.toFixed(1)} dB static · limiter on` : '—'],
    [
      'Measurements',
      `${capturedPoints(state).length} points · ${activePoints(state).length} active`,
    ],
    [
      'Microphone',
      `${micInfo?.model ?? 'No calibration file'} · ${state.draft.orientation}° · ${
        micInfo?.serial ?? '—'
      }`,
    ],
    ['Profile ID', state.savedProfile?.profileId ?? 'assigned on save'],
    ['Room document', state.savedProfile?.roomPath ?? 'room/<id>/profile.json · IR sidecar'],
    ['Analysis', state.analysis?.room?.analysisId ?? 'simulated / mock'],
  ]
  const checked =
    phase === 'verified' || phase === 'marginal' || phase === 'failed' || phase === 'worse'
  const showDone = phase === 'worse' ? worsePick !== null : checked
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.4fr)_minmax(0,0.9fr)]">
      <Panel title="Profile" right={state.savedProfile ? 'saved' : 'not saved yet'}>
        <dl>
          {rows.map(([label, value]) => (
            <KV key={label} label={label} value={value} />
          ))}
        </dl>
        <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Measurement IRs stay on disk and are not deleted by activation.
        </p>
      </Panel>

      <div className="flex flex-col gap-4">
        <Panel title="Save and check" right="1 profile">
          <p
            className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]"
            data-testid={checked ? 'verification-outcome' : undefined}
          >
            {STATUS_COPY[phase]}
          </p>
          {phase === 'checking' && (
            <div className="mt-3">
              <ProgressBar value={state.progress} label="Verification progress" />
            </div>
          )}
          {phase === 'worse' && worsePick === null && (
            <div className="mt-3 flex flex-wrap gap-2">
              <Button size="sm" onClick={keepPreviousFilter}>
                Keep previous filter
              </Button>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => setWorseChoice({ verification: state.verification, pick: 'use' })}
              >
                Use new filter
              </Button>
            </div>
          )}
        </Panel>

        {showDone && (
          <Panel title="Done">
            <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
              {`${profileAgeLabel(new Date(), new Date())} · ${state.draft.name}`}
            </p>
            <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
              <span className="text-[11px] font-medium">Remind me to measure again</span>
              <div className="nf-segmented" role="group" aria-label="Remind me to measure again">
                {REMINDER_CHOICES.map((months) => (
                  <button
                    key={months}
                    type="button"
                    className="nf-segment"
                    aria-pressed={reminderMonths === months}
                    onClick={() => {
                      setReminderMonths(months)
                      writeReminderMonths(months)
                    }}
                  >
                    {reminderLabel(months)}
                  </button>
                ))}
              </div>
            </div>
            <p className="mt-2 border-t border-[var(--nf-color-border-subtle)] pt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Refine adds spots to this survey later from the profile.
            </p>
          </Panel>
        )}
      </div>
    </div>
  )
}
