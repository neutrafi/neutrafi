import { Panel, KV, Hint, ProgressBar, SeriesLegend, type StepProps } from './shared'
import { useEffect, useRef, useState } from 'react'
import { AlertTriangle, Check, CircleAlert, Loader2, Plus } from 'lucide-react'
import { ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import {
  activePoints,
  isDemoSurvey,
  curveSummary,
  loadRefineRecord,
  mockRoomCurve,
  type SurveyState,
  type VerificationResult,
} from '@/lib/survey'
import { applyPhase, seatOutcome, type ApplyPhase } from '@/lib/applyOutcome'
import { strengthName, targetName } from '@/lib/filterSummary'
import {
  getCorrection,
  profileActivate,
  profileList,
  restoreProfileVersion,
  setCorrection,
} from '@/lib/api'
import { remoteFollows, type RemoteViewSpec } from '@/lib/remoteView'
import { usePublishRemoteView, useRemoteActions } from '@/hooks/useRemoteView'
import {
  REMINDER_CHOICES,
  profileAgeLabel,
  reminderLabel,
  useReminderMonths,
  type ReminderMonths,
} from '@/lib/reminder'

/* ------------------------------------------------------------------ */
/* Step 10 — Apply: save, activate and check at the seat, then All set */
/* ------------------------------------------------------------------ */

const GRID = 'grid gap-4 lg:grid-cols-[minmax(0,0.9fr)_minmax(0,1.4fr)]'

type WorsePick = 'keep' | 'use'

export function ApplyStep({ state, engine, onRefine }: StepProps & { onRefine?: () => void }) {
  const phase = applyPhase(state)
  /** The profile active before this survey saved, for "Keep previous filter". */
  const previousActive = useRef<Promise<string | null> | null>(null)
  const startedRef = useRef(false)
  /**
   * The worse choice binds to one verification result, so a re-run check gets
   * its own verdict and its own choice without resetting anything by hand.
   */
  const [worseChoice, setWorseChoice] = useState<{
    verification: VerificationResult | null
    pick: WorsePick
  } | null>(null)
  const [reminderMonths, setReminderMonths, reminderError] = useReminderMonths()

  useEffect(() => {
    previousActive.current ??= profileList()
      .then((list) => list.activeId)
      .catch(() => null)
  }, [])

  // Apply saves, activates and checks on arrival; the footer only retries.
  useEffect(() => {
    if (startedRef.current || state.accepted) return
    if (state.savedProfile || state.busy !== null || !state.design) return
    startedRef.current = true
    void engine.saveAndVerify()
  }, [engine, state.accepted, state.busy, state.design, state.savedProfile])

  // A refine saved over the same profile id, so bringing the old filter back
  // needs the profile's kept previous document, not a switch to another id.
  const restoredPrevious = useRef<VerificationResult | null>(null)
  const refineId = state.refine?.profileId ?? null

  // A re-run verification gets its own verdict and its own choice.
  const worsePick: WorsePick | null =
    worseChoice && worseChoice.verification === state.verification ? worseChoice.pick : null

  const chooseWorse = (pick: WorsePick) => {
    setWorseChoice({ verification: state.verification, pick })
    const savedId = state.savedProfile?.profileId ?? refineId
    if (pick === 'use') {
      if (!savedId) return
      if (savedId && restoredPrevious.current === state.verification) {
        void restoreProfileVersion(savedId, 'refined').catch(() => undefined)
      } else {
        void profileActivate(savedId).catch(() => undefined)
      }
      return
    }
    if (refineId && savedId) {
      restoredPrevious.current = state.verification
      void restoreProfileVersion(savedId, 'previous').catch(() => undefined)
      return
    }
    void (previousActive.current ?? Promise.resolve(null)).then(async (previousId) => {
      try {
        if (previousId && previousId !== savedId) {
          await profileActivate(previousId)
        } else if (previousId && savedId) {
          restoredPrevious.current = state.verification
          await restoreProfileVersion(savedId, 'previous')
        } else {
          const snapshot = await getCorrection()
          await setCorrection({ ...snapshot.settings, enabled: false })
        }
      } catch {
        // The choice stays shown; Correction keeps whatever state it has.
      }
    })
  }

  // Keep previous filter is the recommended answer, so it applies until changed.
  const autoKept = useRef<VerificationResult | null>(null)
  useEffect(() => {
    if (phase !== 'worse' || worsePick !== null || autoKept.current === state.verification) return
    autoKept.current = state.verification
    chooseWorse('keep')
  })

  // The paired phone follows the check; only the worse choice is asked there.
  const remoteOn = remoteFollows(state)
  usePublishRemoteView(applyRemoteView(state, phase, worsePick, reminderMonths), remoteOn)
  useRemoteActions((notice) => {
    if (phase !== 'worse' || state.accepted) return
    if (notice.action === 'keep_previous') chooseWorse('keep')
    else if (notice.action === 'apply') chooseWorse('use')
  }, remoteOn)

  if (state.accepted) {
    return (
      <AllSet
        state={state}
        keptPrevious={worsePick === 'keep'}
        onRefine={onRefine}
        reminderMonths={reminderMonths}
        reminderError={reminderError}
        onReminder={(months) => {
          void setReminderMonths(months)
        }}
      />
    )
  }

  if (phase === 'ready' || phase === 'saving' || phase === 'checking') {
    return <Applying state={state} phase={phase} />
  }

  const result = state.verification
  const outcome = seatOutcome(phase, result ?? { rmsBeforeDb: 0, rmsAfterDb: 0 })
  const Icon =
    outcome.tone === 'live' ? Check : outcome.tone === 'warning' ? AlertTriangle : CircleAlert
  return (
    <div className={GRID}>
      <Panel title="Result">
        <div data-testid="verification-outcome">
          <span className="nf-badge" data-tone={outcome.tone}>
            <Icon className="h-3 w-3" aria-hidden="true" />
            {outcome.pill}
          </span>
          {phase === 'verified' ? (
            <p className="mt-2 flex flex-wrap items-baseline gap-1.5">
              <span className="font-display text-[28px] font-semibold leading-8 tabular-nums">
                {result ? `${result.rmsAfterDb.toFixed(1)} dB` : '—'}
              </span>
              <span className="text-[11px] text-[var(--nf-color-text-secondary)]">
                from target at your seat
              </span>
            </p>
          ) : (
            <>
              <h3 className="mt-2 text-[13px] font-semibold leading-5">{outcome.title}</h3>
              <p className="mt-1 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
                {outcome.body}
              </p>
            </>
          )}
        </div>
        {phase === 'worse' && (
          <div className="mt-3 space-y-2" role="radiogroup" aria-label="Which filter to keep">
            <WorseChoice
              checked={worsePick !== 'use'}
              label="Keep previous filter"
              note="Recommended"
              onSelect={() => chooseWorse('keep')}
            />
            <WorseChoice
              checked={worsePick === 'use'}
              label="Use new filter"
              onSelect={() => chooseWorse('use')}
            />
          </div>
        )}
        {result && (
          <dl className="mt-3">
            <KV label="Before" value={`${result.rmsBeforeDb.toFixed(1)} dB`} />
            <KV label="After" value={`${result.rmsAfterDb.toFixed(1)} dB`} />
            <KV label="Saved to" value={state.draft.name || 'Studio room'} />
          </dl>
        )}
        {result?.curves ? (
          <p
            className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]"
            data-testid="verification-measured"
          >
            Measured at the seat with the new filter on.
          </p>
        ) : null}
      </Panel>
      <SeatGraph state={state} />
    </div>
  )
}

/** The phone's `apply` or `done` view (LOCAL_PROTOCOL §7, copy sheet "Phone"). */
export function applyRemoteView(
  state: SurveyState,
  phase: ApplyPhase,
  worsePick: WorsePick | null,
  reminderMonths: ReminderMonths,
): RemoteViewSpec {
  const name = state.draft.name || 'Studio room'
  if (state.accepted) {
    const reminder = reminderMonths ? ` Next reminder in ${reminderLabel(reminderMonths)}.` : ''
    return {
      view: 'done',
      actions: [],
      data: {
        title: 'All set',
        body:
          worsePick === 'keep'
            ? `Your previous filter is kept.${reminder}`
            : `Correction is on for ${name}.${reminder}`,
      },
    }
  }
  if (phase === 'ready' || phase === 'saving' || phase === 'checking') {
    return {
      view: 'apply',
      actions: [],
      data: {
        title: 'Apply',
        body: 'Hold the phone at your main seat. One sweep plays through the new filter.',
        status:
          phase !== 'checking' ? 'saving' : state.busy === 'verify' ? 'verifying' : 'activating',
      },
    }
  }
  const outcome = seatOutcome(phase, state.verification ?? { rmsBeforeDb: 0, rmsAfterDb: 0 })
  return {
    view: 'apply',
    actions: phase === 'worse' ? ['keep_previous', 'apply'] : [],
    data: {
      title: phase === 'verified' ? 'Verified' : outcome.title,
      body: phase === 'verified' ? `${outcome.title}.` : outcome.body,
      status: phase,
    },
  }
}

const STAGES = ['Saving', 'Activating', 'Verifying at the seat'] as const

function Applying({ state, phase }: { state: SurveyState; phase: ApplyPhase }) {
  // Saving activates the profile, so Activating is done once the save is.
  const current = phase === 'saving' ? 0 : phase === 'checking' ? 2 : -1
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.4fr)_minmax(0,0.9fr)]">
      <Panel title="Applying" right="About a minute">
        <ol className="space-y-2.5" aria-label="Apply progress">
          {STAGES.map((stage, index) => {
            const done = current > index
            const active = current === index
            return (
              <li
                key={stage}
                className="flex items-center gap-2.5 text-[12px]"
                aria-current={active ? 'step' : undefined}
              >
                <span
                  aria-hidden="true"
                  className="grid h-4 w-4 shrink-0 place-items-center rounded-full border border-[var(--nf-color-border-subtle)]"
                >
                  {done && <Check className="h-3 w-3" />}
                </span>
                <span className={active ? 'font-medium' : undefined}>{stage}</span>
                {active && (
                  <Loader2
                    className="ml-auto h-3.5 w-3.5 animate-spin text-[var(--nf-color-text-secondary)]"
                    aria-hidden="true"
                  />
                )}
                {done && <span className="sr-only">done</span>}
              </li>
            )
          })}
        </ol>
        {state.busy === 'verify' && (
          <div className="mt-3">
            <ProgressBar value={state.progress} label="Verification progress" />
          </div>
        )}
        <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
          Hold the mic at your main seat. One sweep plays through the new filter.
        </p>
      </Panel>
      <Panel title="Profile">
        <dl>
          <KV label="Profile" value={state.draft.name || 'Studio room'} />
          <KV label="Target" value={targetName(state)} />
          <KV label="Strength" value={strengthName(state)} />
          <KV label="Spots" value={String(activePoints(state).length)} />
        </dl>
      </Panel>
    </div>
  )
}

function WorseChoice({
  checked,
  label,
  note,
  onSelect,
}: {
  checked: boolean
  label: string
  note?: string
  onSelect: () => void
}) {
  return (
    <button
      type="button"
      role="radio"
      aria-checked={checked}
      onClick={onSelect}
      className="nf-tile flex w-full items-center gap-2.5 px-3 py-2 text-left"
      data-state={checked ? 'selected' : undefined}
    >
      <span
        aria-hidden="true"
        className="grid h-3.5 w-3.5 shrink-0 place-items-center rounded-full border border-[var(--nf-color-text-secondary)]"
      >
        {checked && <span className="h-1.5 w-1.5 rounded-full bg-[var(--nf-color-text-primary)]" />}
      </span>
      <span>
        <span className="block text-[12px] font-medium">{label}</span>
        {note && (
          <span className="block text-[11px] text-[var(--nf-color-text-secondary)]">{note}</span>
        )}
      </span>
    </button>
  )
}

function SeatGraph({ state }: { state: SurveyState }) {
  const result = state.verification
  const curves = result?.curves
  return (
    <Panel title="At your seat" right="Before · after · target">
      {curves?.channels?.left || curves?.channels?.right ? (
        <div className="grid gap-3 md:grid-cols-2" data-testid="verification-channels">
          {(state.draft.setup.channelMode === 'both'
            ? ([['Summed', curves?.channels?.left]] as const)
            : ([
                ['Left', curves?.channels?.left],
                ['Right', curves?.channels?.right],
              ] as const)
          ).map(([label, channel]) =>
            channel ? (
              <div key={label}>
                <p className="mb-1 font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
                  {label}
                </p>
                <ResponseCurve
                  measured={channel.before}
                  target={channel.target}
                  response={channel.after}
                  height={206}
                  showLegend={false}
                  ariaLabel={`${label} response at your seat before, after and target`}
                />
              </div>
            ) : null,
          )}
        </div>
      ) : (
        <ResponseCurve
          measured={curves?.before ?? mockRoomCurve('before', state.draft.targetValues)}
          target={curves?.target ?? mockRoomCurve('target', state.draft.targetValues)}
          response={
            curves?.after ??
            (result?.outcome === 'fail'
              ? mockRoomCurve('before', state.draft.targetValues)
              : mockRoomCurve('after', state.draft.targetValues))
          }
          height={286}
          summary={curves?.after ? curveSummary(curves.after) : undefined}
          showLegend={false}
          ariaLabel="Response at your seat before, after and target"
        />
      )}
      <SeriesLegend
        items={[
          { label: 'Before', colour: 'var(--nf-color-chart-series-measured)', dashed: true },
          { label: 'Target', colour: 'var(--nf-color-chart-series-target)', dashed: true },
          { label: 'After', colour: 'var(--nf-color-chart-series-corrected)' },
        ]}
      />
    </Panel>
  )
}

function AllSet({
  state,
  keptPrevious,
  onRefine,
  reminderMonths,
  reminderError,
  onReminder,
}: {
  state: SurveyState
  keptPrevious: boolean
  onRefine?: () => void
  reminderMonths: ReminderMonths
  reminderError: string | null
  onReminder: (months: ReminderMonths) => void
}) {
  const name = state.draft.name || 'Studio room'
  const demo = isDemoSurvey(state)
  const profileId = state.savedProfile?.profileId
  // Refine needs the survey this profile kept; the demo keeps none.
  const refinable = onRefine !== undefined && !!profileId && loadRefineRecord(profileId) !== null
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.4fr)_minmax(0,0.9fr)]">
      <Panel title="Profile">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-[13px] font-semibold">{name}</span>
          <span className="nf-badge" data-tone="live">
            {profileAgeLabel(new Date(), new Date())}
          </span>
        </div>
        <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
          {keptPrevious
            ? 'Your previous filter is kept.'
            : `Correction on · ${targetName(state)} · ${strengthName(state)}`}
        </p>
        {demo && (
          <p
            className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]"
            data-testid="demo-verification-skipped"
          >
            Verification is skipped because the demo room has no seat.
          </p>
        )}
        <p className="mt-4 text-[12px] font-medium">Remind me to measure again</p>
        <div className="nf-segmented mt-1.5" role="group" aria-label="Remind me to measure again">
          {REMINDER_CHOICES.map((months) => (
            <button
              key={months}
              type="button"
              className="nf-segment"
              aria-pressed={reminderMonths === months}
              onClick={() => onReminder(months)}
            >
              {reminderLabel(months)}
            </button>
          ))}
        </div>
        {reminderError && (
          <p
            role="alert"
            data-testid="reminder-save-error"
            className="mt-1.5 text-[12px] text-[var(--nf-color-feedback-danger)]"
          >
            {reminderError}
          </p>
        )}
        <Hint>A reminder only. Neutrafi never listens in the background.</Hint>
      </Panel>
      <Panel title="Refine">
        <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
          Add more spots to this measurement later. Setup and speakers are kept unless the output
          changes.
        </p>
        {refinable && (
          <Button
            variant="secondary"
            size="sm"
            className="mt-3"
            data-testid="all-set-refine"
            onClick={onRefine}
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
            Refine
          </Button>
        )}
        <Hint>Refine stays on the profile in Calibrate.</Hint>
      </Panel>
    </div>
  )
}
