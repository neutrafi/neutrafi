/**
 * v1.3 `remote_action` payloads (LOCAL_PROTOCOL §7): one builder per action,
 * each carrying the view's `surveyId` and `revision` and the value shape the
 * protocol table fixes for that action.
 */
import type { RemoteAction, RemoteActionId } from '../protocol/types';

/** The view the user acted on; only its identity fields are needed. */
export interface RemoteViewRef {
  surveyId: string;
  revision: number;
}

export type Area = 'seat' | 'sofa';
export type Addon = 'night' | 'dialogue';
export type Strength = 'gentle' | 'normal' | 'strong';
export type Side = 'a' | 'b';
export type BlindAnswer = 'x' | 'y';

/** Actions the protocol sends without a `value` object. */
export type PlainRemoteActionId =
  | 'confirm_setup'
  | 'start_capture'
  | 'retry'
  | 'skip'
  | 'stop_here'
  | 'continue'
  | 'keep_previous'
  | 'apply';

function base(view: RemoteViewRef, action: RemoteActionId): RemoteAction {
  return { surveyId: view.surveyId, revision: view.revision, action };
}

/** Accept the detected devices. */
export function confirmSetup(view: RemoteViewRef): RemoteAction {
  return base(view, 'confirm_setup');
}

/** Where the mic is guided: `choose_area`. */
export function chooseArea(view: RemoteViewRef, area: Area): RemoteAction {
  return { ...base(view, 'choose_area'), value: { area } };
}

/** Tap-to-capture when automatic capture is off. */
export function startCapture(view: RemoteViewRef): RemoteAction {
  return base(view, 'start_capture');
}

/** Repeat the current capture. */
export function retry(view: RemoteViewRef): RemoteAction {
  return base(view, 'retry');
}

/** Skip the current spot. */
export function skip(view: RemoteViewRef): RemoteAction {
  return base(view, 'skip');
}

/** End measuring with the spots taken. */
export function stopHere(view: RemoteViewRef): RemoteAction {
  return base(view, 'stop_here');
}

/** Move on from `target` or `strength`, like Continue on the desktop. */
export function continueStep(view: RemoteViewRef): RemoteAction {
  return base(view, 'continue');
}

/** Plain removal chosen by the user; never proposed from a position (R2). */
export function removeSpot(view: RemoteViewRef, pointId: string): RemoteAction {
  return { ...base(view, 'remove_spot'), value: { pointId } };
}

/** Choose a room target. */
export function pickTarget(view: RemoteViewRef, targetId: string): RemoteAction {
  return { ...base(view, 'pick_target'), value: { targetId } };
}

/** Target fine-tune, both bands in −6…6 dB. */
export function fineTune(view: RemoteViewRef, bassDb: number, trebleDb: number): RemoteAction {
  return { ...base(view, 'fine_tune'), value: { bassDb, trebleDb } };
}

/** Target add-ons. */
export function setAddon(view: RemoteViewRef, addon: Addon, enabled: boolean): RemoteAction {
  return { ...base(view, 'set_addon'), value: { addon, enabled } };
}

/** Correction strength. */
export function setStrength(view: RemoteViewRef, strength: Strength): RemoteAction {
  return { ...base(view, 'set_strength'), value: { strength } };
}

/** Level-matched compare. */
export function abSelect(view: RemoteViewRef, side: Side): RemoteAction {
  return { ...base(view, 'ab_select'), value: { side } };
}

/** Blind test answer. */
export function blindAnswer(view: RemoteViewRef, trialId: string, answer: BlindAnswer): RemoteAction {
  return { ...base(view, 'blind_answer'), value: { trialId, answer } };
}

/** Keep the previous profile after a worse verification. */
export function keepPrevious(view: RemoteViewRef): RemoteAction {
  return base(view, 'keep_previous');
}

/** Save and activate. */
export function apply(view: RemoteViewRef): RemoteAction {
  return base(view, 'apply');
}
