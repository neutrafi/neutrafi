import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { ChevronLeft, CircleAlert, Smartphone, X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { StepRail } from '@/components/calibrate/StepRail'
import {
  STEP_INDEX,
  SURVEY_AREAS,
  SURVEY_STEPS,
  canContinue,
  continueHint,
  loadSavedDraft,
  type SurveyDraft,
  type SurveyEngine,
} from '@/lib/survey'
import * as api from '@/lib/api'
import { createSurveyEngine } from '@/lib/roomApi'
import { phoneResumeNotice, resumeErrorNotice, type PhoneResumeNotice } from '@/lib/phoneResume'
import { PhoneHandoff } from '@/pages/calibrate/PhoneHandoff'
import {
  SurveyStepBody,
  primaryAction,
  stepContext,
  footerNote,
  filterApplied,
  stepHeading,
} from '@/pages/calibrate/SurveySteps'
import { SurveyPhases } from '@/pages/calibrate/SurveyPhases'
import { cn } from '@/lib/utils'
import { LiveTrackingProvider, useLiveTrackingSession } from '@/hooks/useLiveTracking'
import { followPhone, usePhoneSurveySession } from '@/hooks/usePhoneSurveySession'
import {
  useClearRemoteViewOnExit,
  usePublishRemoteView,
  useRemoteActions,
} from '@/hooks/useRemoteView'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { useRoomTargetCatalog } from '@/components/target/useRoomTargetCatalog'
import { useActiveSavedTargets } from '@/components/target/useActiveSavedTargets'
import {
  liveLocating,
  remoteFollows,
  runRemoteAction,
  surveyRemoteView,
  wiredMic,
} from '@/lib/remoteView'

interface RoomSurveyProps {
  mode: 'new' | 'resume' | 'demo' | 'refine'
  initialDraft?: SurveyDraft | null
  /** Refine mode: the saved profile `initialDraft` adds spots to. */
  refine?: { profileId: string; seatAnchor?: { xM: number; yM: number } | null }
  onExit: (keepDraft: boolean) => void
  onComplete: () => void
  /** All set: reopen this survey to add spots to the profile it saved. */
  onRefine?: () => void
}

/**
 * Full-window survey shell (S-CAL-ROOM-*). The tab row is hidden by the app
 * shell while this is mounted; Back / Continue / Cancel live in a fixed
 * footer and the stepper is keyboard navigable.
 */
export function RoomSurvey({
  mode,
  initialDraft,
  refine,
  onExit,
  onComplete,
  onRefine,
}: RoomSurveyProps) {
  const [engine] = useState<SurveyEngine>(() =>
    createSurveyEngine({
      tickMs: 45,
      ticks: 8,
      initialDraft:
        mode === 'resume'
          ? (initialDraft ?? loadSavedDraft())
          : mode === 'refine'
            ? (initialDraft ?? null)
            : null,
      refine: mode === 'refine' ? refine : undefined,
    }),
  )
  const state = useSyncExternalStore(engine.subscribe, engine.getState, engine.getState)
  const host = useHostPermissions()
  const measurementAvailable = host?.liveCorrection !== false
  const tracking = useLiveTrackingSession(
    liveLocating(state),
    state.draft.setup.outputSwapped,
    state.draft.setup.outputPair ?? 0,
    wiredMic(state),
  )
  // The paired phone follows each step; Listen and Apply publish their own view.
  const remoteOn = remoteFollows(state)
  const { catalog } = useRoomTargetCatalog()
  const savedTargets = useActiveSavedTargets()
  usePublishRemoteView(surveyRemoteView(state, tracking, catalog, savedTargets), remoteOn)
  useRemoteActions(
    (notice) => void runRemoteAction(notice, state, engine, tracking, savedTargets),
    remoteOn,
  )
  useClearRemoteViewOnExit(remoteOn)
  const startedRef = useRef(false)
  const completedRef = useRef(false)
  const [cancelOpen, setCancelOpen] = useState(false)
  const [phoneOpen, setPhoneOpen] = useState(false)
  const [phoneNotice, setPhoneNotice] = useState<PhoneResumeNotice | null>(null)
  const phoneAutoRef = useRef(false)
  const resumeRef = useRef<Promise<unknown> | null>(null)

  // Resume mode: reattach the saved phone measurement and report whether the paired
  // phone has reconnected, where it continues, or why it could not.
  useEffect(() => {
    if (mode !== 'resume') return
    let cancelled = false
    let timer: number | undefined
    const draftId = engine.getState().draft.id
    const refresh = () =>
      api
        .remoteSurveyStatus()
        .then((status) => {
          if (!cancelled) setPhoneNotice(phoneResumeNotice(status))
        })
        .catch(() => {
          // A transient poll failure keeps the last notice on screen.
        })
    resumeRef.current = api
      .remoteSurveyResume(draftId)
      .then((resumed) => {
        if (cancelled) return
        setPhoneNotice(phoneResumeNotice(resumed.status))
        if (resumed.status.active) timer = window.setInterval(() => void refresh(), 1_500)
      })
      .catch((error: unknown) => {
        if (!cancelled) setPhoneNotice(resumeErrorNotice(error))
      })
    return () => {
      cancelled = true
      if (timer !== undefined) window.clearInterval(timer)
    }
  }, [engine, mode])

  useEffect(() => {
    if (startedRef.current) return
    startedRef.current = true
    if (mode === 'demo') void engine.startDemo()
    else if (mode === 'resume') engine.resumeSurvey()
    else if (mode === 'refine') engine.refineSurvey()
    else {
      engine.startSurvey()
      const url = new URL(window.location.href)
      url.searchParams.set('mode', 'resume')
      window.history.replaceState(window.history.state, '', url)
    }
    // Permission, inputs and the default output come from the live commands
    // in Tauri and from the deterministic mock client in the browser.
    void engine.loadDevices()
  }, [engine, mode])

  useEffect(() => () => engine.dispose(), [engine])

  useEffect(() => {
    if (state.status !== 'finished' || completedRef.current) return
    completedRef.current = true
    onComplete()
  }, [onComplete, state.status])

  useEffect(() => {
    if (state.stepIndex === STEP_INDEX.results && !state.analysis && state.busy === null) {
      void engine.analyze()
    }
  }, [engine, state.analysis, state.busy, state.stepIndex])

  // Phone microphone: the phone survey runs from Setup, so a paired phone can
  // confirm it, until the wizard is finished or left. Its joined state drives
  // `state.phone`, so live locating and phone captures follow the phone; the
  // pairing sheet opens once, after Setup, when no phone has joined yet.
  const demo =
    mode === 'demo' || state.demo === true || state.draft.name === 'Demo room (simulated)'
  const phoneMic = state.draft.setup.micSource === 'phone'
  const pair = state.draft.setup.outputPair ?? 0
  const phoneSessionError = usePhoneSurveySession(
    phoneMic && state.status === 'active',
    state.status === 'finished',
    {
      draftId: state.draft.id,
      name: state.draft.name,
      pointCount: state.draft.points.length,
      outputRoute: [pair, pair + 1],
    },
    (status) => {
      const phone = followPhone(engine, status)
      const pastSetup = engine.getState().stepIndex > STEP_INDEX.setup
      if (phone === 'none-yet' && pastSetup && !phoneAutoRef.current) {
        phoneAutoRef.current = true
        setPhoneOpen(true)
      }
    },
    resumeRef,
  )

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !cancelOpen) {
        event.preventDefault()
        setCancelOpen(true)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [cancelOpen])

  // The counter walks the 10 v2 steps, so a skipped step (Levels on a phone)
  // keeps its number and the rail agrees with the header.
  const stepNumber = state.stepIndex + 1
  const heading = stepHeading(state)
  const primary = primaryAction(state, tracking.running && tracking.grille !== null)
  const hint = continueHint(state, measurementAvailable)
  const phoneTile = phoneMic && state.stepIndex > STEP_INDEX.setup && state.status === 'active'

  const runPrimary = () => {
    switch (primary.action) {
      case 'capture':
        void engine.capturePoint()
        return
      case 'finish':
        engine.finishEarly()
        return
      case 'save-verify':
        void engine.saveAndVerify()
        return
      case 'accept':
        engine.acceptVerification()
        return
      case 'verify':
        void engine.verify()
        return
      case 'done':
        engine.finish()
        return
      default:
        engine.next()
    }
  }

  return (
    <div className="flex min-h-[calc(100vh-52px)] flex-col" data-testid="room-survey">
      <div className="flex flex-wrap items-center gap-3 px-5 pt-3">
        <Button variant="secondary" size="sm" onClick={() => setCancelOpen(true)}>
          <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
          Exit measurement
        </Button>
        <div className="min-w-0">
          <p className="text-[13px] font-semibold leading-[18px]">Speaker &amp; room measurement</p>
          <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
            {state.draft.name} · {state.draft.seat} · {SURVEY_AREAS[state.draft.area].label}
          </p>
        </div>
        <div className="ml-auto flex items-center gap-2.5">
          <span className="nf-badge !text-[11px]">
            <span className="nf-badge-dot" aria-hidden="true" />
            Draft saved
          </span>
          <span className="nf-meta">
            Step {stepNumber} of {SURVEY_STEPS.length}
          </span>
        </div>
      </div>

      <div className="nf-card mx-5 mt-3 space-y-1.5 px-4 py-2.5">
        <SurveyPhases stepIndex={state.stepIndex} />
        <StepRail
          currentIndex={state.stepIndex}
          maxVisitedIndex={state.stepIndex}
          onSelect={(index) => engine.goToStep(index)}
          busy={state.busy !== null}
        />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-5 py-5">
        <div className="mx-auto w-full max-w-[1120px]">
          {phoneNotice ? (
            <p
              role="status"
              data-testid="phone-resume-notice"
              data-tone={phoneNotice.tone}
              className="nf-notice mb-4 px-3.5 py-2.5 text-[12px] leading-[18px]"
            >
              {phoneNotice.text}
            </p>
          ) : null}
          <div className="mb-4 flex flex-wrap items-baseline justify-between gap-2">
            <div>
              <p className="nf-eyebrow">
                {state.accepted ? 'Done' : `Step ${stepNumber} of ${SURVEY_STEPS.length}`}
              </p>
              <h1 className="mt-0.5 font-display text-[22px] font-semibold leading-7 tracking-[-0.02em]">
                {heading}
              </h1>
            </div>
            <span className="nf-meta">{stepContext(state)}</span>
          </div>

          {state.error && (
            <div
              role="alert"
              data-tone="warning"
              className="nf-notice mb-4 flex items-start gap-2.5 px-3.5 py-2.5"
            >
              <CircleAlert
                className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-feedback-warning)]"
                aria-hidden="true"
              />
              <p className="flex-1 text-[12px] leading-[18px]">{state.error}</p>
              <button
                type="button"
                onClick={() => engine.dismissError()}
                aria-label="Dismiss message"
                className="-m-1 rounded-full p-1 text-[var(--nf-color-text-secondary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-foreground"
              >
                <X className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            </div>
          )}

          <LiveTrackingProvider value={tracking}>
            <SurveyStepBody
              state={state}
              engine={engine}
              onCancel={() => setCancelOpen(true)}
              onRefine={onRefine}
              onPairPhone={() => setPhoneOpen(true)}
              measurementAvailable={measurementAvailable}
            />
          </LiveTrackingProvider>

          {phoneTile && (
            <div className="mt-4 space-y-2">
              <div
                className="nf-tile flex flex-wrap items-center justify-between gap-3 px-4 py-3"
                data-testid="phone-mic-status"
                data-state={state.phone}
              >
                <div className="flex items-center gap-3">
                  <Smartphone
                    className={cn(
                      'h-4 w-4 shrink-0',
                      state.phone === 'failed'
                        ? 'text-[var(--nf-color-feedback-warning)]'
                        : 'text-[var(--nf-color-text-secondary)]',
                    )}
                    aria-hidden="true"
                  />
                  <div role="status">
                    <p className="text-[12px] font-medium">
                      {phoneSessionError
                        ? 'Phone measurement not started'
                        : state.phone === 'paired'
                          ? 'Phone connected'
                          : state.phone === 'failed'
                            ? 'Phone disconnected'
                            : 'Waiting for your phone'}
                    </p>
                    <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                      {phoneSessionError ??
                        (state.phone === 'paired'
                          ? 'The phone is the measurement microphone. Local network only.'
                          : state.phone === 'failed'
                            ? 'Measured spots are saved. Open Calibrate on the phone to rejoin; measuring continues when it is back.'
                            : 'A paired phone joins from its Calibrate tab. A new phone needs the code.')}
                    </p>
                  </div>
                </div>
                {state.phone !== 'paired' ? (
                  <Button variant="secondary" size="sm" onClick={() => setPhoneOpen(true)}>
                    <Smartphone className="h-3.5 w-3.5" aria-hidden="true" />
                    Pair phone
                  </Button>
                ) : null}
              </div>
            </div>
          )}
        </div>
      </div>

      <div className="sticky bottom-0 z-10 px-5 pb-4 pt-2">
        <div className="nf-floating-bar mx-auto flex w-full max-w-[1120px] flex-wrap items-center gap-2 px-3 py-2.5">
          <Button
            variant="secondary"
            size="sm"
            onClick={() => engine.back()}
            disabled={state.stepIndex === 0 || state.busy !== null || state.accepted === true}
          >
            Back
          </Button>
          {!filterApplied(state) && (
            <Button variant="ghost" size="sm" onClick={() => setCancelOpen(true)}>
              Cancel measurement
            </Button>
          )}
          <p
            className={cn(
              'mx-2 hidden min-w-0 flex-1 text-[11px] leading-4 sm:block',
              // Busy is progress, not a problem: only blockers read in the warning tone.
              state.busy === null && (primary.hint || hint)
                ? 'text-[var(--nf-color-feedback-warning)]'
                : 'text-[var(--nf-color-text-tertiary)]',
            )}
          >
            {primary.hint ?? hint ?? footerNote(state)}
          </p>
          <Button
            size="sm"
            onClick={runPrimary}
            disabled={
              primary.disabled ||
              (primary.action === 'next' && !canContinue(state)) ||
              (!measurementAvailable && state.stepIndex <= STEP_INDEX.measure)
            }
            data-testid="survey-primary"
          >
            {primary.label}
          </Button>
        </div>
      </div>

      {phoneOpen && (
        <PhoneHandoff
          name={state.draft.name}
          pointCount={state.draft.points.length}
          outputRoute={[state.draft.setup.outputPair ?? 0, (state.draft.setup.outputPair ?? 0) + 1]}
          draftId={state.draft.id}
          onClose={() => setPhoneOpen(false)}
        />
      )}

      {cancelOpen && (
        <div className="fixed inset-0 z-[var(--nf-z-dialog)] flex items-center justify-center p-4">
          <div
            className="absolute inset-0 bg-[var(--nf-color-surface-scrim)]"
            onClick={() => setCancelOpen(false)}
            aria-hidden="true"
          />
          <div
            role="dialog"
            aria-modal="true"
            aria-labelledby="cancel-survey-title"
            aria-describedby="cancel-survey-copy"
            className="nf-dialog relative z-10 w-full max-w-[460px] p-6 animate-nf-rise-in"
          >
            <h2 id="cancel-survey-title" className="text-[17px] font-semibold leading-6">
              Stop this measurement?
            </h2>
            <p
              id="cancel-survey-copy"
              className="mt-1.5 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]"
            >
              {demo
                ? 'Nothing is playing in the demo room. You can keep the draft and continue later, or discard the points collected so far.'
                : 'The sweep stops, the device is released and playback returns. You can keep the draft and continue later, or discard the points collected so far.'}
            </p>
            <div className="mt-5 flex flex-wrap justify-end gap-2">
              <Button variant="ghost" size="sm" onClick={() => setCancelOpen(false)}>
                Keep measuring
              </Button>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => {
                  setCancelOpen(false)
                  engine.exitSurvey(true)
                  onExit(true)
                }}
              >
                Keep draft &amp; exit
              </Button>
              <Button
                variant="destructive"
                size="sm"
                onClick={() => {
                  setCancelOpen(false)
                  engine.exitSurvey(false)
                  onExit(false)
                }}
              >
                Discard &amp; exit
              </Button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
