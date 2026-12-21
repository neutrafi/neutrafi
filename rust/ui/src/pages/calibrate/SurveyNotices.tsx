import { CircleAlert, X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import type { PhoneResumeNotice } from '@/lib/phoneResume'
import type { SurveyEngine, SurveyState } from '@/lib/survey'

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
