import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { ChevronLeft, CircleAlert, Smartphone, X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { StepRail } from '@/components/calibrate/StepRail'
import {
  STEP_INDEX,
  SURVEY_FLOWS,
  canContinue,
  capturedPoints,
  continueHint,
  loadSavedDraft,
  stepPath,
  BUDGET_BY_ID,
  type SurveyDraft,
  type SurveyEngine,
  type SurveyFlow,
} from '@/lib/survey'
import * as api from '@/lib/api'
import { createSurveyEngine } from '@/lib/roomApi'
import { phoneResumeNotice, resumeErrorNotice, type PhoneResumeNotice } from '@/lib/phoneResume'
import { PhoneHandoff } from '@/pages/calibrate/PhoneHandoff'
import {
  SurveyStepBody,
  primaryAction,
  stepContext,
  stepHeading,
} from '@/pages/calibrate/SurveySteps'
import { SurveyModeChoice } from '@/pages/calibrate/SurveyModeChoice'
import { SurveyPhases } from '@/pages/calibrate/SurveyPhases'
import { cn } from '@/lib/utils'

interface RoomSurveyProps {
  mode: 'new' | 'resume' | 'demo'
  initialDraft?: SurveyDraft | null
  /** A flow picked on the hub starts the survey directly, without the choice screen. */
  initialFlow?: SurveyFlow | null
  onExit: (keepDraft: boolean) => void
  onComplete: () => void
}

/**
 * Full-window survey shell (S-CAL-ROOM-*). The tab row is hidden by the app
 * shell while this is mounted; Back / Continue / Cancel live in a fixed
 * footer and the stepper is keyboard navigable.
 */
export function RoomSurvey({
  mode,
  initialDraft,
  initialFlow,
  onExit,
  onComplete,
}: RoomSurveyProps) {
  const [engine] = useState<SurveyEngine>(() =>
    createSurveyEngine({
      tickMs: 45,
      ticks: 8,
      initialDraft: mode === 'resume' ? (initialDraft ?? loadSavedDraft()) : null,
    }),
  )
  const state = useSyncExternalStore(engine.subscribe, engine.getState, engine.getState)
  const startedRef = useRef(false)
  const completedRef = useRef(false)
  const [cancelOpen, setCancelOpen] = useState(false)
  const [phoneOpen, setPhoneOpen] = useState(false)
  const [phoneNotice, setPhoneNotice] = useState<PhoneResumeNotice | null>(null)
  // A new measurement starts with the Quick / Detailed choice (decision 18),
  // unless the hub already picked a flow.
  const [chosenFlow, setChosenFlow] = useState<SurveyFlow | null>(initialFlow ?? null)
  const awaitingMode = mode === 'new' && chosenFlow === null
  const designAttemptRef = useRef<unknown>(null)
  const reviewedRef = useRef<unknown>(null)
  const autoFinishRef = useRef(false)
  const phoneAutoRef = useRef(false)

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
    api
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
    if (startedRef.current || awaitingMode) return
    startedRef.current = true
    if (mode === 'demo') void engine.startDemo()
    else if (mode === 'resume') engine.resumeSurvey()
    else {
      engine.startSurvey(chosenFlow ?? 'detailed')
      const url = new URL(window.location.href)
      url.searchParams.set('mode', 'resume')
      window.history.replaceState(window.history.state, '', url)
    }
    // Permission, inputs and the default output come from the live commands
    // in Tauri and from the deterministic mock client in the browser.
    void engine.loadDevices()
  }, [awaitingMode, chosenFlow, engine, mode])

  useEffect(() => () => engine.dispose(), [engine])

  useEffect(() => {
    if (state.status !== 'finished' || completedRef.current) return
    completedRef.current = true
    onComplete()
  }, [onComplete, state.status])

  useEffect(() => {
    if (state.stepIndex === 6 && !state.analysis && state.busy === null) {
      void engine.analyze()
    }
  }, [engine, state.analysis, state.busy, state.stepIndex])

  useEffect(() => {
    if (state.stepIndex !== 10) return
    if (state.verification || state.busy !== null) return
    void engine.verify()
  }, [engine, state.busy, state.stepIndex, state.verification])

  const flow = state.draft.flow
  const budgetPoints = BUDGET_BY_ID[state.draft.budget].points

  // Quick mode: the last planned position finishes the measurement by itself.
  useEffect(() => {
    if (flow !== 'quick' || state.status !== 'active') return
    if (state.stepIndex !== STEP_INDEX.measure || state.busy !== null || state.error) return
    if (autoFinishRef.current || capturedPoints(state).length < budgetPoints) return
    autoFinishRef.current = true
    engine.finishEarly()
  }, [budgetPoints, engine, flow, state])

  // Quick mode: design with the defaults as soon as the analysis is in, then
  // move to the single review screen.
  useEffect(() => {
    if (flow !== 'quick' || state.stepIndex !== STEP_INDEX.analyze || state.busy !== null) return
    if (state.analysis && !state.design && designAttemptRef.current !== state.analysis) {
      designAttemptRef.current = state.analysis
      void engine.designCorrection()
      return
    }
    if (state.design && reviewedRef.current !== state.design) {
      reviewedRef.current = state.design
      engine.next()
    }
  }, [engine, flow, state.analysis, state.busy, state.design, state.stepIndex])

  // Phone microphone: open the pairing sheet once, where capturing starts.
  useEffect(() => {
    if (state.status !== 'active' || state.draft.setup.micSource !== 'phone') return
    if (phoneAutoRef.current || state.stepIndex < STEP_INDEX.points) return
    phoneAutoRef.current = true
    setPhoneOpen(true)
    engine.openPhone()
  }, [engine, state.draft.setup.micSource, state.status, state.stepIndex])

  useEffect(() => {
    if (awaitingMode) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !cancelOpen) {
        event.preventDefault()
        setCancelOpen(true)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [awaitingMode, cancelOpen])

  const path = stepPath(state.draft)
  const stepNumber = Math.max(0, path.indexOf(state.stepIndex)) + 1
  const heading = stepHeading(state)
  const primary = primaryAction(state)
  const hint = continueHint(state)
  const phoneEligible =
    state.stepIndex >= STEP_INDEX.points && state.stepIndex <= STEP_INDEX.measure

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
      case 'check-level':
        void engine.checkLevel().then(() => {
          if (engine.getState().level.state === 'good') engine.next()
        })
        return
      default:
        engine.next()
    }
  }

  const closePhone = () => {
    engine.closePhone()
    setPhoneOpen(false)
  }

  if (awaitingMode) {
    return <SurveyModeChoice onChoose={setChosenFlow} onBack={() => onExit(true)} />
  }

  return (
    <div
      className="flex min-h-[calc(100vh-52px)] flex-col"
      data-testid="room-survey"
      data-flow={flow}
    >
      <div className="flex flex-wrap items-center gap-3 px-5 pt-3">
        <Button variant="secondary" size="sm" onClick={() => setCancelOpen(true)}>
          <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
          Exit measurement
        </Button>
        <div className="min-w-0">
          <p className="text-[13px] font-semibold leading-[18px]">Speaker &amp; room measurement</p>
          <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
            {state.draft.name} · {state.draft.seat} · {SURVEY_FLOWS[flow].label}
          </p>
        </div>
        <div className="ml-auto flex items-center gap-2.5">
          <span className="nf-badge !text-[11px]">
            <span className="nf-badge-dot" aria-hidden="true" />
            Draft saved
          </span>
          <span className="nf-meta">
            Step {stepNumber} of {path.length}
          </span>
        </div>
      </div>

      <div className="nf-card mx-5 mt-3 space-y-1.5 px-4 py-2.5">
        <SurveyPhases flow={flow} stepIndex={state.stepIndex} />
        {flow === 'detailed' && (
          <StepRail
            currentIndex={state.stepIndex}
            maxVisitedIndex={state.stepIndex}
            onSelect={(index) => engine.goToStep(index)}
            busy={state.busy !== null}
          />
        )}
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
                Step {stepNumber} of {path.length}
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

          <SurveyStepBody
            state={state}
            engine={engine}
            onOpenPhone={() => {
              setPhoneOpen(true)
              engine.openPhone()
            }}
            onCancel={() => setCancelOpen(true)}
          />

          {phoneEligible && (
            <div className="mt-4 space-y-2">
              <div className="nf-tile flex flex-wrap items-center justify-between gap-3 px-4 py-3">
                <div className="flex items-center gap-3">
                  <Smartphone
                    className="h-4 w-4 shrink-0 text-[var(--nf-color-text-secondary)]"
                    aria-hidden="true"
                  />
                  <div>
                    <p className="text-[12px] font-medium">Continue on phone from here</p>
                    <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                      Use the phone as the measurement microphone. Local network only.
                    </p>
                  </div>
                </div>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => {
                    setPhoneOpen(true)
                    engine.openPhone()
                  }}
                >
                  <Smartphone className="h-3.5 w-3.5" aria-hidden="true" />
                  Continue on phone
                </Button>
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
            disabled={state.stepIndex === 0 || state.busy !== null}
          >
            Back
          </Button>
          <Button variant="ghost" size="sm" onClick={() => setCancelOpen(true)}>
            Cancel measurement
          </Button>
          <p
            className={cn(
              'mx-2 hidden min-w-0 flex-1 text-[11px] leading-4 sm:block',
              // Busy is progress, not a problem: only blockers read in the warning tone.
              state.busy === null && (primary.hint || hint)
                ? 'text-[var(--nf-color-feedback-warning)]'
                : 'text-[var(--nf-color-text-tertiary)]',
            )}
          >
            {primary.hint ?? hint ?? 'Draft saved after every point.'}
          </p>
          <Button
            size="sm"
            onClick={runPrimary}
            disabled={
              primary.disabled ||
              (primary.action === 'next' && state.stepIndex !== 10 && !canContinue(state))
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
          onClose={closePhone}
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
              The sweep stops, the device is released and playback returns. You can keep the draft
              and continue later, or discard the points collected so far.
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
