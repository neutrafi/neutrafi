/**
 * The phone side of the v1.3 calibration remote (LOCAL_PROTOCOL §7): a thin
 * renderer of `remote_view` plus the live dot from `position_update`. The
 * desktop writes every user-facing string inside `data`; the phone draws the
 * view's fields and one button per action id in `actions`, and answers with
 * `remote_action` carrying the view's revision.
 */
import React, { useEffect, useRef } from 'react'
import { Button, Screen } from '../components/ui'
import { Notice, openAppSettings } from '../components/Notice'
import {
  apply as applyAction,
  blindAnswer,
  confirmSetup,
  continueStep,
  keepPrevious,
  retry as retryAction,
  skip as skipAction,
  startCapture,
  stopHere,
  type RemoteViewRef,
} from '../state/remoteActions'
import { useApp } from '../state/AppState'
import type { PositionUpdate, RemoteAction, RemoteActionId, RemoteView } from '../protocol/types'
import { SetupConfirmView } from './survey/SetupConfirmView'
import { SpeakersView } from './survey/SpeakersView'
import { LevelsView } from './survey/LevelsView'
import { AreaView } from './survey/AreaView'
import { MeasureView } from './survey/MeasureView'
import { ResultsView } from './survey/ResultsView'
import { TargetView } from './survey/TargetView'
import { StrengthView } from './survey/StrengthView'
import { ListenView } from './survey/ListenView'
import { ApplyView } from './survey/ApplyView'
import { DoneView } from './survey/DoneView'
import { ErrorView } from './survey/ErrorView'
import { ViewHead } from './survey/ViewParts'

// ---------------------------------------------------------------------------
// Action buttons (LOCAL_PROTOCOL §7 remote_action; labels are the phone's own)

function ActionButtons({
  view,
  onAction,
}: {
  view: RemoteView
  onAction: (action: RemoteAction) => void
}) {
  const ref: RemoteViewRef = { surveyId: view.surveyId, revision: view.revision }
  const offers = (id: RemoteActionId) => view.actions.includes(id)
  const worse = view.view === 'apply' && view.data.status === 'worse'
  const listen = view.view === 'listen' ? view.data : undefined
  const buttons: Array<{
    key: string
    label: string
    variant: 'primary' | 'secondary'
    run: () => void
  }> = []
  if (offers('confirm_setup')) {
    buttons.push({
      key: 'confirm_setup',
      label: 'Confirm',
      variant: 'primary',
      run: () => onAction(confirmSetup(ref)),
    })
  }
  if (offers('start_capture')) {
    buttons.push({
      key: 'start_capture',
      label: 'Measure',
      variant: 'primary',
      run: () => onAction(startCapture(ref)),
    })
  }
  if (offers('continue')) {
    buttons.push({
      key: 'continue',
      label: 'Continue',
      variant: 'primary',
      run: () => onAction(continueStep(ref)),
    })
  }
  if (offers('retry')) {
    // While a speaker is still being found, starting over is a side door.
    const listening =
      view.view === 'speakers' &&
      !(view.data.speakers ?? []).some((speaker) => speaker.state === 'failed')
    buttons.push({
      key: 'retry',
      label: view.view === 'levels' ? 'Test level' : 'Retry',
      variant: listening || offers('continue') ? 'secondary' : 'primary',
      run: () => onAction(retryAction(ref)),
    })
  }
  if (offers('keep_previous')) {
    buttons.push({
      key: 'keep_previous',
      label: 'Keep previous filter',
      variant: 'primary',
      run: () => onAction(keepPrevious(ref)),
    })
  }
  if (offers('apply')) {
    buttons.push({
      key: 'apply',
      label: worse ? 'Use new filter' : 'Apply',
      variant: 'primary',
      run: () => onAction(applyAction(ref)),
    })
  }
  const trialId = listen?.blind?.trialId
  if (offers('blind_answer') && trialId) {
    buttons.push({
      key: 'blind_answer_x',
      label: `I prefer ${listen?.labels?.a ?? 'X'}`,
      variant: 'secondary',
      run: () => onAction(blindAnswer(ref, trialId, 'x')),
    })
    buttons.push({
      key: 'blind_answer_y',
      label: `I prefer ${listen?.labels?.b ?? 'Y'}`,
      variant: 'secondary',
      run: () => onAction(blindAnswer(ref, trialId, 'y')),
    })
  }
  if (offers('skip')) {
    buttons.push({
      key: 'skip',
      label: view.view === 'apply' ? 'Finish without the check' : 'Skip spot',
      variant: 'secondary',
      run: () => onAction(skipAction(ref)),
    })
  }
  if (offers('stop_here')) {
    buttons.push({
      key: 'stop_here',
      label: 'Stop here',
      variant: 'secondary',
      run: () => onAction(stopHere(ref)),
    })
  }
  return (
    <>
      {buttons.map((button) => (
        <Button
          key={button.key}
          label={button.label}
          variant={button.variant}
          height={48}
          onPress={button.run}
        />
      ))}
    </>
  )
}
// ---------------------------------------------------------------------------
// The view switch

/** Renders one `remote_view`; exported for the render tests. */
export function RemoteSurveyView({
  view,
  position,
  onAction,
  recording = false,
  captureProgress = 0,
  notice = null,
  onClearNotice,
  micBlocked = false,
  onLeave,
}: {
  view: RemoteView
  position: PositionUpdate | null
  onAction: (action: RemoteAction) => void
  /** The phone is recording a sweep; nothing may tick or buzz. */
  recording?: boolean
  /** How far the recording is, 0–100. */
  captureProgress?: number
  /** A message from the phone or the desktop, shown above the view. */
  notice?: string | null
  onClearNotice?: () => void
  /** Microphone access was refused: offer Settings. */
  micBlocked?: boolean
  /** Leave this phone's part of the survey; always offered, even with no actions. */
  onLeave?: () => void
}) {
  const title = view.data.title ?? ''
  const bodyText = view.data.body
  let body: React.ReactNode
  switch (view.view) {
    case 'setup_confirm':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <SetupConfirmView data={view.data} />
        </>
      )
      break
    case 'speakers':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <SpeakersView data={view.data} />
        </>
      )
      break
    case 'levels':
      body = (
        <>
          <ViewHead title={title} />
          <LevelsView data={view.data} />
        </>
      )
      break
    case 'area':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <AreaView view={view} data={view.data} onAction={onAction} />
        </>
      )
      break
    case 'measure':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <MeasureView
            data={view.data}
            position={position}
            recording={recording}
            captureProgress={captureProgress}
            retry={view.actions.includes('retry')}
          />
        </>
      )
      break
    case 'results':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <ResultsView view={view} data={view.data} onAction={onAction} />
        </>
      )
      break
    case 'target':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <TargetView view={view} data={view.data} onAction={onAction} />
        </>
      )
      break
    case 'strength':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <StrengthView view={view} data={view.data} onAction={onAction} />
        </>
      )
      break
    case 'listen':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <ListenView view={view} data={view.data} onAction={onAction} />
        </>
      )
      break
    case 'apply':
      body = (
        <>
          <ViewHead title={title} bodyText={bodyText} />
          <ApplyView data={view.data} />
        </>
      )
      break
    case 'done':
      body = <DoneView data={view.data} />
      break
    case 'error':
      body = <ErrorView data={view.data} />
      break
    default:
      body = <ViewHead title={title} bodyText={bodyText} />
  }
  return (
    <Screen contentStyle={{ gap: 14 }}>
      {notice ? <Notice text={notice} onDismiss={onClearNotice ?? (() => undefined)} /> : null}
      {micBlocked ? (
        <Button label="Open Settings" variant="secondary" height={44} onPress={openAppSettings} />
      ) : null}
      {body}
      <ActionButtons view={view} onAction={onAction} />
      {onLeave ? (
        <Button label="Leave survey" variant="secondary" height={48} onPress={onLeave} />
      ) : null}
    </Screen>
  )
}

/** The calibration tab while the desktop drives a survey through `remote_view`. */
export function RemoteSurveyScreen() {
  const {
    remoteView,
    remotePosition,
    sendRemoteAction,
    surveyView,
    captureProgress,
    notice,
    clearNotice,
    micBlocked,
    leaveSurvey,
  } = useApp()
  // An older warning, such as a stopped microphone, ends with the step it was about.
  const kind = remoteView?.view
  const lastKind = useRef(kind)
  useEffect(() => {
    if (kind && lastKind.current && kind !== lastKind.current) clearNotice()
    lastKind.current = kind
  }, [kind, clearNotice])
  if (!remoteView) return null
  return (
    <RemoteSurveyView
      view={remoteView}
      position={remotePosition}
      onAction={sendRemoteAction}
      recording={surveyView === 'capturing'}
      captureProgress={captureProgress}
      notice={notice}
      onClearNotice={clearNotice}
      micBlocked={micBlocked}
      onLeave={leaveSurvey}
    />
  )
}
