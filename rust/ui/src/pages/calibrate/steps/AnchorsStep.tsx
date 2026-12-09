import { Panel, FieldLabel, type StepProps } from './shared'
import { useState } from 'react'
import { AlertTriangle, Volume2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { ANCHOR_SPEAKERS } from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Step 4 — Reference points                                          */
/* ------------------------------------------------------------------ */

export function AnchorsStep({ state, engine }: StepProps) {
  const anchors = state.draft.anchors
  const [distances, setDistances] = useState({ left: '2.10', right: '2.05', height: '1.20' })
  const twoOnly = anchors.length === 2
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.3fr)_minmax(0,1fr)]">
      <Panel title="Which speakers can play a locating chirp?" right={`${anchors.length} selected`}>
        <div className="grid gap-2 sm:grid-cols-2" role="group" aria-label="Reference speakers">
          {ANCHOR_SPEAKERS.map((speaker) => {
            const enabled = anchors.includes(speaker.id)
            const id = `anchor-${speaker.id}`
            return (
              <label
                key={speaker.id}
                htmlFor={id}
                data-selected={enabled}
                className="nf-tile flex cursor-pointer items-center gap-2.5 !rounded-[14px] px-3.5 py-2.5 text-[12px]"
              >
                <Checkbox
                  id={id}
                  checked={enabled}
                  onCheckedChange={() => engine.toggleAnchor(speaker.id)}
                />
                {speaker.label}
              </label>
            )
          })}
        </div>
        <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
          {anchors.length < 2
            ? 'At least two reference points are needed.'
            : twoOnly
              ? '2 points → left/right only. With two speakers, Neutrafi won’t claim height.'
              : '3+ points enable 3-D locating. A missing sub is allowed.'}
        </p>
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <Button variant="secondary" size="sm" onClick={() => engine.testChirps()}>
            <Volume2 className="h-3.5 w-3.5" aria-hidden="true" />
            Test chirps
          </Button>
          <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
            Each speaker plays in turn, quietly.
          </span>
        </div>
        {state.error && (
          <p className="mt-2 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]">
            <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            {state.error}
          </p>
        )}
      </Panel>

      <Panel title="Geometry (optional)" right="switches to manual locating">
        <div className="grid grid-cols-3 gap-2">
          {[
            ['left', 'Distance L'],
            ['right', 'Distance R'],
            ['height', 'Mic height'],
          ].map(([key, label]) => (
            <div key={key}>
              <FieldLabel htmlFor={`geometry-${key}`}>{label}</FieldLabel>
              <div className="mt-1 flex items-center gap-1">
                <Input
                  id={`geometry-${key}`}
                  inputMode="decimal"
                  value={distances[key as keyof typeof distances]}
                  onChange={(event) =>
                    setDistances((current) => ({ ...current, [key]: event.target.value }))
                  }
                  className="h-8 font-mono text-[11px]"
                />
                <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
                  m
                </span>
              </div>
            </div>
          ))}
        </div>
        <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Entering distances switches to manual locating. Distances are validated 0.3–10 m;
          inconsistent geometry warns but does not block.
        </p>
        <p className="mt-2 nf-well px-2.5 py-2 font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
          Tracking · {anchors.length >= 3 ? '3-D' : '2-D'}
        </p>
      </Panel>
    </div>
  )
}
