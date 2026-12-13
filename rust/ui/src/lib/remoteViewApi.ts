import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { isTauri } from './api'

/** Survey screens the phone can show (protocol v1.3 `remote_view.view`). */
export type RemoteViewId =
  | 'setup_confirm'
  | 'speakers'
  | 'levels'
  | 'area'
  | 'measure'
  | 'results'
  | 'target'
  | 'strength'
  | 'listen'
  | 'apply'
  | 'done'
  | 'error'

/** Actions the phone may send back (protocol v1.3 `remote_action.action`). */
export type RemoteActionId =
  | 'confirm_setup'
  | 'choose_area'
  | 'start_capture'
  | 'retry'
  | 'skip'
  | 'stop_here'
  | 'continue'
  | 'remove_spot'
  | 'pick_target'
  | 'fine_tune'
  | 'set_addon'
  | 'set_strength'
  | 'ab_select'
  | 'blind_answer'
  | 'keep_previous'
  | 'apply'

/** Payload of the desktop's `remote://action` event. */
export interface RemoteActionNotice {
  surveyId: string
  action: RemoteActionId
  value?: unknown
}

export const REMOTE_ACTION_EVENT = 'remote://action'

/**
 * Show a survey step on the paired phone. The desktop ignores it while Remote
 * is off or no phone survey is open; the browser build has no phone.
 */
export async function remoteViewPublish(
  view: RemoteViewId,
  actions: RemoteActionId[],
  data: Record<string, unknown> = {},
): Promise<void> {
  if (!isTauri) return
  await invoke('remote_view_publish', { view, actions, data })
}

export async function remoteViewClear(): Promise<void> {
  if (!isTauri) return
  await invoke('remote_view_clear')
}

/** Listen for actions the phone picks; returns the unsubscribe function. */
export async function onRemoteAction(
  handler: (notice: RemoteActionNotice) => void,
): Promise<() => void> {
  if (!isTauri) return () => {}
  return listen<RemoteActionNotice>(REMOTE_ACTION_EVENT, (event) => handler(event.payload))
}
