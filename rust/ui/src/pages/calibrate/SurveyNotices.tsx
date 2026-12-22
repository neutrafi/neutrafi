import { CircleAlert, X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import type { PhoneResumeNotice } from '@/lib/phoneResume'
import { calibrationFileFor, rememberMicForDevice } from '@/lib/deviceHints'
import { capturedPoints, STEP_INDEX, type SurveyEngine, type SurveyState } from '@/lib/survey'
import { levelCheckNeeded, micFileNeeded } from '@/lib/survey/surveyMic'
import { useMicImport } from './steps/MicStep'

/** Asks for the calibration file of a mic that replaced another during the survey. */
function ReplacementMicNotice({ state, engine }: { state: SurveyState; engine: SurveyEngine }) {
  const micImport = useMicImport(state, engine, false)
  const { inputUid, input } = state.draft.setup
  const device = state.inputs.find((candidate) => candidate.uid === inputUid)
  const saved = device && calibrationFileFor(device, micImport.library)
  const measured = capturedPoints(state).length > 0
  return (
    <div
      role="alert"
      data-tone="warning"
      data-testid="replacement-mic-file"
      className="nf-notice mb-4 flex flex-wrap items-center gap-2.5 px-3.5 py-2.5"
    >
      <div className="min-w-0 flex-1 text-[12px] leading-[18px]">
        <p>
          {input} needs its own calibration file. Measuring is paused until you choose.
          {measured && ' Spots measured before keep the file of the earlier microphone.'}
        </p>
        {micImport.importError && <p className="mt-1">{micImport.importError}</p>}
      </div>
      {saved && (
        <Button
          size="sm"
          disabled={micImport.importing}
          onClick={() => void micImport.importText(saved.calibrationText, saved.fileName)}
        >
          Use {saved.fileName}
        </Button>
      )}
      <Button
        variant={saved ? 'secondary' : 'default'}
        size="sm"
        disabled={micImport.importing}
        onClick={() => micImport.openPicker()}
      >
        Upload calibration file
      </Button>
      <Button
        variant="ghost"
        size="sm"
        onClick={() => {
          rememberMicForDevice(inputUid, null)
          engine.setSetup({ flatMicFor: inputUid })
        }}
      >
        Continue uncalibrated
      </Button>
      {micImport.input}
    </div>
  )
}

/** Notices above the survey step: phone resume, swapped devices and errors. */
export function SurveyNotices({
  state,
  engine,
  phoneNotice,
}: {
  state: SurveyState
  engine: SurveyEngine
  phoneNotice: PhoneResumeNotice | null
}) {
  return (
    <>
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
      {state.pendingInput && (
        <div
          role="alert"
          data-tone="warning"
          className="nf-notice mb-4 flex flex-wrap items-center gap-2.5 px-3.5 py-2.5"
        >
          <p className="flex-1 text-[12px] leading-[18px]">
            {state.pendingInput.from} is no longer connected. Neutrafi would measure with{' '}
            {state.pendingInput.to.name} instead. Measuring is paused until you confirm.
          </p>
          <Button size="sm" onClick={() => engine.setInput(state.pendingInput!.to.uid)}>
            Use {state.pendingInput.to.name}
          </Button>
          <Button variant="ghost" size="sm" onClick={() => engine.keepInputWaiting()}>
            Keep {state.pendingInput.from}
          </Button>
        </div>
      )}
      {!state.pendingInput && state.stepIndex > STEP_INDEX.setup && micFileNeeded(state.draft) && (
        <ReplacementMicNotice state={state} engine={engine} />
      )}
      {!state.pendingInput &&
        !state.busy &&
        !micFileNeeded(state.draft) &&
        levelCheckNeeded(state.draft) &&
        (state.stepIndex === STEP_INDEX.area || state.stepIndex === STEP_INDEX.measure) && (
          <div
            role="alert"
            data-tone="warning"
            data-testid="replacement-mic-level"
            className="nf-notice mb-4 flex flex-wrap items-center gap-2.5 px-3.5 py-2.5"
          >
            <p className="flex-1 text-[12px] leading-[18px]">
              The new microphone needs its own level check. Measuring is paused until you run it.
            </p>
            <Button size="sm" onClick={() => engine.goToStep(STEP_INDEX.levels)}>
              Check the level
            </Button>
          </div>
        )}
      {state.pendingOutput && (
        <div
          role="alert"
          data-tone="warning"
          className="nf-notice mb-4 flex flex-wrap items-center gap-2.5 px-3.5 py-2.5"
        >
          <p className="flex-1 text-[12px] leading-[18px]">
            {state.pendingOutput.from} is no longer the output. Neutrafi would measure with{' '}
            {state.pendingOutput.to.name || 'the new output'} instead. Measuring is paused until you
            confirm.
          </p>
          <Button size="sm" onClick={() => engine.confirmOutput()}>
            Use {state.pendingOutput.to.name || 'the new output'}
          </Button>
          <Button variant="ghost" size="sm" onClick={() => engine.keepOutputWaiting()}>
            Keep {state.pendingOutput.from}
          </Button>
        </div>
      )}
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
          <div className="min-w-0 flex-1">
            <p className="text-[12px] leading-[18px]">{state.error}</p>
            {state.errorDetail?.message === state.error && (
              <details className="mt-1 text-[11px] leading-4">
                <summary className="cursor-pointer select-none font-medium">Details</summary>
                <p className="mt-1 break-words font-mono">{state.errorDetail.raw}</p>
              </details>
            )}
          </div>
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
    </>
  )
}
