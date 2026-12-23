import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { ChevronLeft } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { StepRail } from '@/components/calibrate/StepRail'
import {
  STEP_INDEX,
  SURVEY_AREAS,
  SURVEY_STEPS,
  canContinue,
  continueHint,
  loadSavedDraft,
  type SavedRoomProfile,
  type SurveyDraft,
  type SurveyEngine,
  type SurveyEngineOptions,
} from '@/lib/survey'
import * as api from '@/lib/api'
import { releaseMeasureDevices } from '@/lib/measureApi'
import { createSurveyEngine } from '@/lib/roomApi'
import { phoneResumeNotice, resumeErrorNotice, type PhoneResumeNotice } from '@/lib/phoneResume'
import { PhoneHandoff } from '@/pages/calibrate/PhoneHandoff'
import {
  SurveyStepBody,
  primaryAction,
  stepContext,
  footerNote,
  stepHeading,
} from '@/pages/calibrate/SurveySteps'
import { SurveyPhases } from '@/pages/calibrate/SurveyPhases'
import { VerifyCheckStep } from '@/pages/calibrate/verify/VerifyCheckStep'
import { VerifySetupBody } from '@/pages/calibrate/verify/VerifySetupBody'
import { useVerifyCheck } from '@/pages/calibrate/verify/useVerifyCheck'
import type { VerifySetupIssue } from '@/pages/calibrate/verify/VerifyCheckStep'
import { SurveyNotices } from '@/pages/calibrate/SurveyNotices'
import { SurveyPhoneTile } from '@/pages/calibrate/SurveyPhoneTile'
import { VerifyExitDialog } from '@/pages/calibrate/verify/VerifyExitDialog'
import { cn } from '@/lib/utils'
import { LiveTrackingProvider, useLiveTrackingSession } from '@/hooks/useLiveTracking'
import { useMainSwitch } from '@/hooks/useMainSwitch'
import { followPhone, usePhoneSurveySession } from '@/hooks/usePhoneSurveySession'
import {
  useClearRemoteViewOnExit,
  usePublishRemoteView,
  useRemoteActions,
} from '@/hooks/useRemoteView'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { useRoomTargetCatalog } from '@/components/target/useRoomTargetCatalog'
import { useSurveySavedTargets } from '@/components/target/useSurveySavedTargets'
import {
  liveLocating,
  remoteFollows,
  runRemoteAction,
  surveyRemoteView,
  wiredMic,
} from '@/lib/remoteView'

interface RoomSurveyProps {
  mode: 'new' | 'resume' | 'demo' | 'refine' | 'verify'
  initialDraft?: SurveyDraft | null
  /** Refine mode: the saved profile `initialDraft` adds spots to. */
  refine?: SurveyEngineOptions['refine']
  /** Verify mode: the saved room profile and the survey it kept. */
  verify?: { profileId: string; profile: SavedRoomProfile }
  onExit: (keepDraft: boolean) => void
  onComplete: () => void
  /** All set: reopen this survey to add spots to the profile it saved. */
  onRefine?: () => void
  /** Verify: start a new measurement instead of checking this room. */
  onMeasureAgain?: () => void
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
  verify,
  onExit,
  onComplete,
  onRefine,
  onMeasureAgain,
}: RoomSurveyProps) {
  const verifyMode = mode === 'verify'
  const [verifyStep, setVerifyStep] = useState<'setup' | 'check'>('setup')
  const [engine] = useState<SurveyEngine>(() =>
    createSurveyEngine({
      tickMs: 45,
      ticks: 8,
      persist: !verifyMode,
      initialDraft:
        mode === 'resume'
          ? (initialDraft ?? loadSavedDraft())
          : mode === 'refine'
            ? (initialDraft ?? null)
            : mode === 'verify'
              ? (initialDraft ?? null)
              : null,
      refine: mode === 'refine' ? refine : undefined,
      verify: verifyMode && verify ? { profileId: verify.profileId } : undefined,
    }),
  )
  const state = useSyncExternalStore(engine.subscribe, engine.getState, engine.getState)
  const verifyCheck = useVerifyCheck({
    profileId: verify?.profileId ?? '',
    draft: state.draft,
    enabled: verifyMode,
  })
  const { turn } = useMainSwitch()
  const host = useHostPermissions()
  const measurementAvailable = host?.roomMeasurement !== false
  const wired = wiredMic(state)
  const tracking = useLiveTrackingSession(
    liveLocating(state),
    state.draft.setup.outputSwapped,
    state.draft.setup.outputPair ?? 0,
    wired,
  )
  // A wired mic that went silent may be unplugged: a new device list names it.
  const micLost = wired !== null && tracking.ended !== null && tracking.ended !== 'stopped'
  useEffect(() => {
    if (micLost) void engine.loadDevices()
  }, [engine, micLost])
  // The paired phone follows each step; Listen and Apply publish their own view.
  const remoteOn = remoteFollows(state) && !verifyMode
  const { catalog } = useRoomTargetCatalog()
  const savedTargets = useSurveySavedTargets(state)
  // The desktop drops a view sent before its phone survey is open.
  const [phoneSurveyOpen, setPhoneSurveyOpen] = useState(false)
  usePublishRemoteView(
    surveyRemoteView(state, tracking, catalog, savedTargets),
    remoteOn && phoneSurveyOpen,
  )
  const [phoneOpen, setPhoneOpen] = useState(false)
  useRemoteActions((notice) => {
    // A phone that leads needs no pairing code, and the sheet would hide the step.
    setPhoneOpen(false)
    void runRemoteAction(notice, state, engine, tracking, savedTargets)
  }, remoteOn)
  useClearRemoteViewOnExit(remoteOn)
  const startedRef = useRef(false)
  const headingRef = useRef<HTMLHeadingElement>(null)
  const completedRef = useRef(false)
  const [cancelOpen, setCancelOpen] = useState(false)
  // Phone calibration takes on Setup are lost when Setup is left, so leaving asks first.
  const [takesUnsaved, setTakesUnsaved] = useState(false)
  const [leaveAsk, setLeaveAsk] = useState<(() => void) | null>(null)
  const leaveStep = useCallback(
    (go: () => void) => {
      if (takesUnsaved && engine.getState().stepIndex === STEP_INDEX.setup) setLeaveAsk(() => go)
      else go()
    },
    [engine, takesUnsaved],
  )
  const requestExit = useCallback(() => {
    const { stepIndex, savedProfile, busy } = engine.getState()
    if (!verifyMode && stepIndex === STEP_INDEX.apply && savedProfile && busy === null) {
      // The filter is saved and on: there is nothing to keep or to discard.
      engine.acceptVerification()
      engine.finish()
    } else leaveStep(() => setCancelOpen(true))
  }, [engine, leaveStep, verifyMode])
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
    if (verifyMode) engine.startVerify()
    else if (mode === 'demo') void engine.startDemo()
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
  }, [engine, mode, verifyMode])

  useEffect(
    () => () => {
      engine.dispose()
      void releaseMeasureDevices()
    },
    [engine],
  )

  useEffect(() => {
    if (state.status !== 'finished' || completedRef.current) return
    completedRef.current = true
    onComplete()
  }, [onComplete, state.status])

  useEffect(() => {
    // A failed analysis waits for the person; it would only fail again.
    if (
      state.stepIndex === STEP_INDEX.results &&
      !state.analysis &&
      state.busy === null &&
      state.error === null
    ) {
      void engine.analyze()
    }
  }, [engine, state.analysis, state.busy, state.error, state.stepIndex])

  // Phone microphone: the phone survey runs from Setup, so a paired phone can
  // confirm it, until the wizard is finished or left. Its joined state drives
  // `state.phone`, so live locating and phone captures follow the phone; the
  // pairing sheet opens once, after Setup, when no phone has joined yet.
  const demo =
    mode === 'demo' || state.demo === true || state.draft.name === 'Demo room (simulated)'
  const phoneMic = state.draft.setup.micSource === 'phone'
  const pair = state.draft.setup.outputPair ?? 0
  const verifySetupIssue: VerifySetupIssue | null =
    verifyMode && verifyStep === 'check'
      ? phoneMic && state.phone !== 'paired'
        ? {
            reason: 'Pair the phone before checking.',
            action: 'Pair phone',
            run: () => setPhoneOpen(true),
          }
        : (() => {
            const hint = continueHint(state, measurementAvailable)
            return hint
              ? { reason: hint, action: 'Back to setup', run: () => setVerifyStep('setup') }
              : null
          })()
      : null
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
      setPhoneSurveyOpen(status.active)
      const phone = followPhone(engine, status)
      const pastSetup = verifyMode
        ? verifyStep === 'check'
        : engine.getState().stepIndex > STEP_INDEX.setup
      if (phone === 'none-yet' && pastSetup && !phoneAutoRef.current) {
        phoneAutoRef.current = true
        setPhoneOpen(true)
      }
    },
    resumeRef,
  )
  useEffect(() => {
    if (!verifyMode || verifyStep !== 'check' || !phoneMic || state.status !== 'active') return
    if (state.phone !== 'paired' && !phoneAutoRef.current) {
      phoneAutoRef.current = true
      setPhoneOpen(true)
    }
  }, [phoneMic, state.phone, state.status, verifyMode, verifyStep])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || cancelOpen) return
      // Escape clears a text field or slider; it must not open Exit mid-typing or mid-step.
      const tag = (event.target as HTMLElement | null)?.tagName
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return
      if (engine.getState().busy !== null) return
      // A dialog open on top (Change setup, Pair phone) owns its own Escape.
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return
      event.preventDefault()
      requestExit()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [cancelOpen, engine, requestExit])
  // Each step's heading takes focus so a keyboard or screen-reader user hears the change.
  const shownHeadingRef = useRef(state.stepIndex)
  useEffect(() => {
    const step = verifyMode ? (verifyStep === 'check' ? 1 : 0) : state.stepIndex
    if (shownHeadingRef.current === step) return
    shownHeadingRef.current = step
    headingRef.current?.focus()
  }, [state.stepIndex, verifyMode, verifyStep])

  // The counter walks the 10 v2 steps, so a skipped step (Levels on a phone)
  // keeps its number and the rail agrees with the header.
  const stepNumber = verifyMode ? (verifyStep === 'setup' ? 1 : 2) : state.stepIndex + 1
  const totalSteps = verifyMode ? 2 : SURVEY_STEPS.length
  const heading = verifyMode
    ? verifyStep === 'setup'
      ? 'Confirm your setup'
      : 'Check at your seat'
    : stepHeading(state)
  const verifyPrimary =
    verifyStep === 'setup'
      ? {
          label: 'Continue',
          disabled: state.busy !== null || !canContinue(state) || !measurementAvailable,
          action: 'verify-next' as const,
          hint: continueHint(state, measurementAvailable),
        }
      : verifyCheck.busy
        ? {
            label: 'Checking…',
            disabled: true,
            action: 'verify-busy' as const,
            hint: 'Hold the mic at your main seat.',
          }
        : verifyCheck.result
          ? { label: 'Done', disabled: false, action: 'verify-done' as const, hint: null }
          : verifySetupIssue
            ? {
                label: 'Check',
                disabled: true,
                action: 'verify-run' as const,
                hint: verifySetupIssue.reason,
              }
            : verifyCheck.blockersLoaded && verifyCheck.blockers.length > 0
              ? {
                  label: 'Check',
                  disabled: true,
                  action: 'verify-run' as const,
                  hint: verifyCheck.blockers[0].text,
                }
              : {
                  label: verifyCheck.error ? 'Check again' : 'Check',
                  disabled: !verifyCheck.blockersLoaded,
                  action: 'verify-run' as const,
                  hint: null,
                }
  const primary = verifyMode
    ? verifyPrimary
    : primaryAction(state, tracking.running && tracking.grille !== null)
  const hint = continueHint(state, measurementAvailable)
  const footerHint = verifyMode
    ? (primary.hint ??
      (verifyStep === 'setup'
        ? 'Nothing is saved during this check.'
        : verifyCheck.busy
          ? 'Do not move the mic.'
          : verifyCheck.result
            ? 'The result is saved with the room.'
            : (verifyCheck.error ?? 'Nothing is saved during this check.')))
    : (primary.hint ?? hint ?? footerNote(state))
  const phoneTile =
    phoneMic &&
    (verifyMode ? verifyStep === 'check' : state.stepIndex > STEP_INDEX.setup) &&
    state.status === 'active'

  const runPrimary = () => {
    switch (primary.action) {
      case 'verify-next':
        setVerifyStep('check')
        return
      case 'verify-run':
        void verifyCheck.run()
        return
      case 'verify-done':
        engine.exitSurvey(false)
        onExit(true)
        return
      case 'verify-busy':
        return
      case 'capture':
        void engine.capturePoint()
        return
      case 'finish':
        engine.finishEarly()
        return
      case 'save-verify':
        void engine.saveAndVerify(() => turn(true))
        return
      case 'accept':
        engine.acceptVerification()
        return
      case 'verify':
        void engine.verify(() => turn(true))
        return
      case 'done':
        engine.finish()
        return
      default:
        leaveStep(() => engine.next())
    }
  }

  return (
    <div className="flex min-h-[calc(100vh-52px)] flex-col" data-testid="room-survey">
      <div className="flex flex-wrap items-center gap-3 px-5 pt-3">
        <Button variant="secondary" size="sm" onClick={requestExit}>
          <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
          Exit measurement
        </Button>
        <div className="min-w-0">
          <p className="text-[13px] font-semibold leading-[18px]">
            {verifyMode ? 'Verify at your seat' : 'Speaker & room measurement'}
          </p>
          <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
            {verifyMode
              ? `${verify?.profile.name ?? 'Saved room'} · ${verifyStep === 'setup' ? 'Setup' : 'Check'}`
              : `${state.draft.name} · ${state.draft.seat} · ${SURVEY_AREAS[state.draft.area].label}`}
          </p>
        </div>
        <div className="ml-auto flex items-center gap-2.5">
          {!state.accepted && !(verifyMode && verifyCheck.result) && (
            <span
              className="nf-badge !text-[11px]"
              data-tone={!verifyMode && state.draftSaveFailed ? 'warning' : undefined}
              role="status"
            >
              <span className="nf-badge-dot" aria-hidden="true" />
              {verifyMode
                ? 'Nothing saved'
                : state.draftSaveFailed
                  ? 'Draft not saved'
                  : 'Draft saved'}
            </span>
          )}
          <span className="nf-meta">
            Step {stepNumber} of {totalSteps}
          </span>
        </div>
      </div>

      {verifyMode ? (
        <div className="nf-card mx-5 mt-3 px-4 py-2.5">
          <p className="text-[12px] text-[var(--nf-color-text-secondary)]">
            {verifyStep === 'setup'
              ? 'Setup · confirm the mic and output from the saved measurement'
              : 'Check · one sweep at your seat against the saved filter'}
          </p>
        </div>
      ) : (
        <div className="nf-card mx-5 mt-3 space-y-1.5 px-4 py-2.5">
          <SurveyPhases stepIndex={state.stepIndex} />
          <StepRail
            currentIndex={state.stepIndex}
            maxVisitedIndex={state.stepIndex}
            onSelect={(index) => leaveStep(() => engine.goToStep(index))}
            busy={state.busy !== null}
          />
        </div>
      )}

      <div className="min-h-0 flex-1 overflow-y-auto px-5 py-5">
        <div className="mx-auto w-full max-w-[1120px]">
          <SurveyNotices state={state} engine={engine} phoneNotice={phoneNotice} />
          <div className="mb-4 flex flex-wrap items-baseline justify-between gap-2">
            <div>
              <p className="nf-eyebrow">
                {state.accepted && !verifyMode ? 'Done' : `Step ${stepNumber} of ${totalSteps}`}
              </p>
              <h1
                ref={headingRef}
                tabIndex={-1}
                className="mt-0.5 font-display text-[22px] font-semibold leading-7 tracking-[-0.02em] focus:outline-none"
              >
                {heading}
              </h1>
            </div>
            <span className="nf-meta">
              {verifyMode
                ? verifyStep === 'setup'
                  ? (verify?.profile.name ?? 'Saved room')
                  : 'One sweep at the seat'
                : stepContext(state)}
            </span>
          </div>

          {verifyMode ? (
            verifyStep === 'setup' ? (
              <VerifySetupBody
                state={state}
                engine={engine}
                measurementAvailable={measurementAvailable}
                onPhoneTakesChange={setTakesUnsaved}
              />
            ) : (
              <VerifyCheckStep
                draft={state.draft}
                check={verifyCheck}
                setupIssue={verifySetupIssue}
                onMeasureAgain={() => {
                  engine.exitSurvey(false)
                  if (onMeasureAgain) onMeasureAgain()
                  else onExit(false)
                }}
              />
            )
          ) : (
            <LiveTrackingProvider value={tracking}>
              <SurveyStepBody
                state={state}
                engine={engine}
                onCancel={requestExit}
                onRefine={onRefine}
                onPairPhone={() => setPhoneOpen(true)}
                measurementAvailable={measurementAvailable}
                onPhoneTakesChange={setTakesUnsaved}
              />
            </LiveTrackingProvider>
          )}

          {phoneTile && (
            <SurveyPhoneTile
              state={state}
              phoneSessionError={phoneSessionError}
              onPair={() => setPhoneOpen(true)}
            />
          )}
        </div>
      </div>

      <div data-bottom-bar className="sticky bottom-0 z-10 px-5 pb-4 pt-2">
        <div className="nf-floating-bar mx-auto flex w-full max-w-[1120px] flex-wrap items-center gap-2 px-3 py-2.5">
          <Button
            variant="secondary"
            size="sm"
            onClick={() => {
              if (verifyMode) {
                if (verifyStep === 'check') {
                  verifyCheck.cancel()
                  setVerifyStep('setup')
                }
              } else leaveStep(() => engine.back())
            }}
            disabled={
              verifyMode
                ? verifyStep === 'setup' || verifyCheck.busy
                : state.stepIndex === 0 || state.busy !== null || state.accepted === true
            }
          >
            Back
          </Button>
          <p
            className={cn(
              'mx-2 hidden min-w-0 flex-1 text-[11px] leading-4 sm:block',
              // Busy is progress, not a problem: only blockers read in the warning tone.
              (verifyMode
                ? Boolean(primary.hint) || Boolean(verifySetupIssue)
                : state.busy === null && Boolean(primary.hint || hint)) &&
                (verifyMode ? !verifyCheck.busy && !verifyCheck.result : true)
                ? 'text-[var(--nf-color-feedback-warning)]'
                : 'text-[var(--nf-color-text-tertiary)]',
            )}
          >
            {footerHint}
          </p>
          <Button
            size="sm"
            onClick={runPrimary}
            disabled={
              primary.disabled ||
              (!verifyMode && primary.action === 'next' && !canContinue(state)) ||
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

      {leaveAsk && (
        <AccessibleDialog
          title="Leave Setup without saving the phone takes?"
          description="The phone recordings are not saved yet. Leaving now discards them."
          onClose={() => setLeaveAsk(null)}
          widthClass="max-w-[460px]"
          footer={
            <>
              <Button variant="ghost" size="sm" onClick={() => setLeaveAsk(null)}>
                Stay on Setup
              </Button>
              <Button
                variant="destructive"
                size="sm"
                onClick={() => {
                  const go = leaveAsk
                  setLeaveAsk(null)
                  setTakesUnsaved(false)
                  go()
                }}
              >
                Leave without saving
              </Button>
            </>
          }
        />
      )}
      {cancelOpen &&
        (verifyMode ? (
          <VerifyExitDialog
            onClose={() => setCancelOpen(false)}
            onExit={() => {
              setCancelOpen(false)
              verifyCheck.cancel()
              engine.exitSurvey(false)
              onExit(true)
            }}
          />
        ) : (
          <AccessibleDialog
            title="Exit this measurement?"
            description={
              demo
                ? 'You can keep the draft and continue later, or discard the spots measured so far.'
                : 'The test sound stops and your music plays again. You can keep the draft and continue later, or discard the spots measured so far.'
            }
            onClose={() => setCancelOpen(false)}
            widthClass="max-w-[460px]"
            footer={
              <>
                <Button variant="ghost" size="sm" onClick={() => setCancelOpen(false)}>
                  Cancel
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
                  Keep draft and exit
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
                  Discard and exit
                </Button>
              </>
            }
          />
        ))}
    </div>
  )
}
