import { Panel, KV, type StepProps } from './shared'
import { useState } from 'react'
import { Check } from 'lucide-react'
import { Checkbox } from '@/components/ui/checkbox'
import { activePoints, capturedPoints } from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Step 10 — Apply                                                    */
/* ------------------------------------------------------------------ */

export function ApplyStep({ state }: StepProps) {
  const design = state.design
  const [activate, setActivate] = useState(true)
  const [verifyAfter, setVerifyAfter] = useState(true)
  const micInfo =
    state.draft.micId === 'imported' && state.draft.importedMic ? state.draft.importedMic : null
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
        <Panel title="After saving" right="1 profile">
          <label className="flex cursor-pointer items-start gap-2 rounded-field px-1 py-1.5">
            <Checkbox
              checked={activate}
              onCheckedChange={(value) => setActivate(value === true)}
              aria-label="Activate after saving"
            />
            <span>
              <span className="block text-[11px] font-medium">Activate after saving</span>
              <span className="block text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Turns Correction on for {state.draft.setup.output}.
              </span>
            </span>
          </label>
          <label className="flex cursor-pointer items-start gap-2 rounded-field px-1 py-1.5">
            <Checkbox
              checked={verifyAfter}
              onCheckedChange={(value) => setVerifyAfter(value === true)}
              aria-label="Verify after activating"
            />
            <span>
              <span className="block text-[11px] font-medium">Verify after activating</span>
              <span className="block text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                One held-out point at the seat · about 40 s.
              </span>
            </span>
          </label>
          <p className="mt-2 border-t border-[var(--nf-color-border-subtle)] pt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Activation turns Correction on. Volume is unaffected. A 30 ms fade-in avoids a click.
          </p>
          {state.savedProfile && (
            <p className="mt-2 flex items-center gap-1.5 text-[11px] text-[var(--nf-color-feedback-live)]">
              <Check className="h-3 w-3" aria-hidden="true" />
              Profile saved. Verify to mark it confident.
            </p>
          )}
        </Panel>
      </div>
    </div>
  )
}
