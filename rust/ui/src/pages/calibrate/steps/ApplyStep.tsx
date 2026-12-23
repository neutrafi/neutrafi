import { Panel, KV, Hint, ProgressBar, type StepProps } from './shared'
import { SeatVerification } from './SeatVerification'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Check, Loader2, Plus } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
  activePoints,
  isDemoSurvey,
  loadRefineRecord,
  measuredOutput,
  type SoundMove,
  type SurveyDraft,
  type SurveyState,
  type VerificationResult,
} from '@/lib/survey'
import { applyPhase, seatOutcome, type ApplyPhase } from '@/lib/applyOutcome'
import { strengthName, targetName } from '@/lib/filterSummary'
import { NotHeardNotice } from '@/components/NotHeardNotice'
import { profileActivate, restoreProfileVersion } from '@/lib/api'
import { FLAT_PROFILE_ID } from '@/lib/profiles'
import { outputSounds } from '@/lib/soundsApi'
import { measuredChannels, playAsBefore, playOnMeasuredChannels } from '@/lib/measuredChannels'
import { remoteFollows, type RemoteViewSpec } from '@/lib/remoteView'
import { useMainSwitch } from '@/hooks/useMainSwitch'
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

type WorsePick = 'keep' | 'use'

export function ApplyStep({ state, engine, onRefine }: StepProps & { onRefine?: () => void }) {
  const phase = applyPhase(state)
  const { turn } = useMainSwitch()
  const measured = measuredOutput(state.draft)
  /** The profile the measured output used before this survey saved, for "Keep previous filter". */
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
  const switching = useRef(Promise.resolve())
  const [lastSwitchFailure, setSwitchFailure] = useState<{
    verification: VerificationResult | null
    pick: WorsePick
    message: string
  } | null>(null)
  const [reminderMonths, setReminderMonths, reminderError] = useReminderMonths()

  useEffect(() => {
    previousActive.current ??= outputSounds()
      .then(({ playing, sounds }) => sounds[measured ?? playing ?? '']?.correction ?? null)
      .catch(() => null)
  }, [measured])

  // Apply saves, activates and checks on arrival; the footer only retries.
  useEffect(() => {
    if (startedRef.current || state.accepted) return
    if (state.savedProfile || state.busy !== null || !state.design) return
    startedRef.current = true
    void engine.saveAndVerify(() => turn(true))
  }, [engine, state.accepted, state.busy, state.design, state.savedProfile, turn])

  // A refine saved over the same profile id, so bringing the old filter back
  // needs the profile's kept previous document, not a switch to another id.
  const restoredPrevious = useRef<VerificationResult | null>(null)
  const refineId = state.refine?.profileId ?? null

  // A re-run verification gets its own verdict and its own choice.
  const worsePick: WorsePick | null =
    worseChoice && worseChoice.verification === state.verification ? worseChoice.pick : null

  const switchFailure =
    lastSwitchFailure?.verification === state.verification ? lastSwitchFailure : null
  /** The filter that is on: a failed switch leaves the other one. */
  const activePick: WorsePick | null = switchFailure
    ? switchFailure.pick === 'keep'
      ? 'use'
      : 'keep'
    : worsePick

  /** Turn on the filter `pick` names; rejects when the other one is still on. */
  const switchFilter = async (pick: WorsePick, verification: VerificationResult | null) => {
    const savedId = state.savedProfile?.profileId ?? refineId
    if (pick === 'use') {
      if (!savedId) return
      if (restoredPrevious.current === verification) await restoreProfileVersion(savedId, 'refined')
      else await profileActivate(savedId, measured)
      restoredPrevious.current = null
      return
    }
    const previousId = refineId ?? (await previousActive.current)
    if (previousId && previousId === savedId) {
      await restoreProfileVersion(savedId, 'previous')
      restoredPrevious.current = verification
    } else {
      // Without a filter before this one, the profile without one plays.
      await profileActivate(previousId ?? FLAT_PROFILE_ID, measured)
    }
  }

  /** True once the sound went back with the previous filter. */
  const [soundBack, setSoundBack] = useState(false)
  /** The new filter plays on the measured channels, the previous one where it played before. */
  const moveSound = async (pick: WorsePick) => {
    if (!state.soundMove) return
    try {
      if (pick === 'use') {
        await playOnMeasuredChannels(state.draft)
        setSoundBack(false)
      } else setSoundBack(await playAsBefore(state.draft, state.soundMove))
    } catch {
      // The filter has switched, and the sentence keeps saying where the sound is.
    }
  }

  const chooseWorse = (pick: WorsePick) => {
    const verification = state.verification
    setWorseChoice({ verification, pick })
    // One switch at a time: a later choice must not overtake the one before it.
    switching.current = switching.current
      .then(() => switchFilter(pick, verification))
      .then(() => moveSound(pick))
      .then(
        () => setSwitchFailure(null),
        (error: unknown) => setSwitchFailure({ verification, pick, message: messageOf(error) }),
      )
  }

  // Keep previous filter is the recommended answer, so it applies until changed.
  const autoKept = useRef<VerificationResult | null>(null)
  useEffect(() => {
    if (phase !== 'worse' || worsePick !== null || autoKept.current === state.verification) return
    autoKept.current = state.verification
    chooseWorse('keep')
  })

  // The paired phone follows the check, answers the worse choice and moves on.
  const remoteOn = remoteFollows(state)
  usePublishRemoteView(applyRemoteView(state, phase, activePick, reminderMonths), remoteOn)
  useRemoteActions((notice) => {
    if (!applyRemoteView(state, phase, activePick, reminderMonths).actions.includes(notice.action))
      return
    if (notice.action === 'keep_previous') chooseWorse('keep')
    else if (notice.action === 'apply') chooseWorse('use')
    else if (notice.action === 'retry') {
      const neutrafiOn = () => turn(true)
      void (state.savedProfile ? engine.verify(neutrafiOn) : engine.saveAndVerify(neutrafiOn))
    } else engine.acceptVerification()
  }, remoteOn)

  if (state.accepted) {
    return (
      <AllSet
        state={state}
        keptPrevious={activePick === 'keep'}
        onRefine={onRefine}
        reminderMonths={reminderMonths}
        reminderError={reminderError}
        onReminder={(months) => {
          void setReminderMonths(months)
        }}
      />
    )
  }

  const moved = state.soundMove && (
    <p role="status" className="mt-3 text-[12px] leading-[18px]" data-testid="sound-moved">
      {soundBack ? soundBackText(state.soundMove) : soundMovedText(state.draft)}
    </p>
  )
  if (isApplying(phase)) {
    const unchecked = phase === 'checking' && state.busy === null
    return (
      <Applying
        state={state}
        phase={phase}
        moved={moved}
        onSkip={unchecked ? () => engine.acceptVerification() : null}
      />
    )
  }

  const result = state.verification!
  const outcome = seatOutcome(phase, result)
  return (
    <SeatVerification
      draft={state.draft}
      verification={result}
      phase={phase}
      outcome={outcome}
      rows={[
        { label: 'Before', value: `${result.rmsBeforeDb.toFixed(1)} dB` },
        { label: 'After', value: `${result.rmsAfterDb.toFixed(1)} dB` },
        { label: 'Saved to', value: state.draft.name || 'Studio room' },
      ]}
      note={
        result.comparedWith === 'previous'
          ? 'Before is your previous filter. Both were measured at the seat just now.'
          : 'Before is the room without correction, as the survey measured it.'
      }
    >
      {moved}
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
          {switchFailure && (
            <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-danger)]">
              {`The ${switchFailure.pick === 'keep' ? 'new' : 'previous'} filter is still on: ${switchFailure.message}`}
            </p>
          )}
        </div>
      )}
    </SeatVerification>
  )
}

function soundMovedText(draft: SurveyDraft): string {
  const [left, right] = measuredChannels(draft)
  return `Sound moved to channels ${left} and ${right} of ${draft.setup.output}, where this room was measured.`
}

function soundBackText({ from }: SoundMove): string {
  return `Sound is back on ${from ? from.name : 'channels 1 and 2'}.`
}

/** Apply is still at work, so there is no result to judge yet. */
function isApplying(phase: ApplyPhase): phase is 'ready' | 'previous' | 'saving' | 'checking' {
  return ['ready', 'previous', 'saving', 'checking'].includes(phase)
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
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
            : `Room correction is on for ${name}.${reminder}`,
      },
    }
  }
  if (isApplying(phase) && state.busy === null && (state.savedProfile || state.error)) {
    // It stopped: the check gave no result, or nothing could be saved.
    const saved = state.savedProfile
      ? 'The filter is saved and on. The check is still missing.'
      : 'Nothing was saved.'
    return {
      view: 'apply',
      actions: state.savedProfile ? ['retry', 'skip'] : ['retry'],
      data: {
        title: 'Apply',
        body: state.error ? `${state.error} ${saved}` : saved,
        status: state.savedProfile ? 'verifying' : 'saving',
      },
    }
  }
  if (isApplying(phase)) {
    return {
      view: 'apply',
      actions: [],
      data: {
        title: 'Apply',
        body: 'Hold the phone at your main seat. The filter in use plays first, then the new one.',
        status:
          phase !== 'checking' ? 'saving' : state.busy === 'verify' ? 'verifying' : 'activating',
      },
    }
  }
  const outcome = seatOutcome(phase, state.verification!)
  return {
    view: 'apply',
    actions: phase === 'worse' ? ['keep_previous', 'apply'] : ['continue'],
    data: {
      title: phase === 'verified' ? 'Verified' : outcome.title,
      body: phase === 'verified' ? `${outcome.title}.` : outcome.body,
      status: phase,
    },
  }
}

const STAGES = [
  'Measuring the filter in use',
  'Saving',
  'Activating',
  'Verifying at the seat',
] as const
/** Saving activates the profile, so Activating is done once the save is. */
const STAGE_OF = { ready: -1, previous: 0, saving: 1, checking: 3 }

function Applying({
  state,
  phase,
  moved,
  onSkip,
}: {
  state: SurveyState
  phase: keyof typeof STAGE_OF
  moved: ReactNode
  /** Set when the check at the seat stopped without a result. */
  onSkip: (() => void) | null
}) {
  const current = STAGE_OF[phase]
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.4fr)_minmax(0,0.9fr)]">
      <Panel title="Applying" right={onSkip ? undefined : 'About a minute'}>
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
                {active && state.busy !== null && (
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
            <ProgressBar value={state.progress} label="Sweep progress" />
          </div>
        )}
        {moved}
        <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
          Hold the mic at your main seat and keep it still. A sweep plays through the filter in use,
          then one through the new filter.
        </p>
        <NotHeardNotice effect="the check would measure the room without the new filter" />
        {onSkip && (
          <Button variant="secondary" size="sm" className="mt-3" onClick={onSkip}>
            Finish without the check
          </Button>
        )}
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
            : `Room correction on · ${targetName(state)} · ${strengthName(state)}`}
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
        <Hint>You can also refine it later from Calibrate.</Hint>
      </Panel>
    </div>
  )
}
