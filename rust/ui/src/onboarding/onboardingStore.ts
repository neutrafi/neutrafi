import { useSyncExternalStore } from 'react'
import { isTauri } from '@/lib/api'
import { readPref, writePref } from '@/lib/uiPrefs'

/**
 * First-run state (decision 13). Persisted in the webview's local storage.
 *
 * The wizard auto-opens once in the desktop app. In a plain browser (dev
 * server, Playwright) it stays closed unless the URL has `?onboarding=1`, so
 * existing flows are never blocked; Settings › General can always re-open it.
 * The Home checklist only appears after the wizard was finished or skipped.
 */

export interface OnboardingState {
  wizardDone: boolean
  checklistDismissed: boolean
  outputConfirmed: boolean
  /** The Permissions step was read, so macOS may ask about system audio. */
  permissionsSeen: boolean
  /** Allow was pressed in the Volume keys step. macOS then restarts the app, and setup goes on there. */
  volumeKeysAsked: boolean
  pluginSkipped: boolean
  phoneSkipped: boolean
}

const KEY = 'neutrafi.onboarding.v1'

const INITIAL: OnboardingState = {
  wizardDone: false,
  checklistDismissed: false,
  outputConfirmed: false,
  permissionsSeen: false,
  volumeKeysAsked: false,
  pluginSkipped: false,
  phoneSkipped: false,
}

let state: OnboardingState = { ...INITIAL, ...readPref<Partial<OnboardingState>>(KEY, {}) }
let wizardOpen = false
const listeners = new Set<() => void>()
let snapshot = { state, wizardOpen }

function publish(): void {
  snapshot = { state, wizardOpen }
  listeners.forEach((listener) => listener())
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export function getOnboarding(): OnboardingState {
  return state
}

/** The tray window has a copy of its own, so what is stored can be newer than this one. */
function readStored(): void {
  state = { ...state, ...readPref<Partial<OnboardingState>>(KEY, {}) }
}

window.addEventListener('storage', (event) => {
  if (event.key !== KEY) return
  readStored()
  publish()
})

export function updateOnboarding(patch: Partial<OnboardingState>): void {
  readStored()
  state = { ...state, ...patch }
  writePref(KEY, state)
  publish()
}

export function openWizard(): void {
  wizardOpen = true
  publish()
}

/** Close the wizard. Finishing and skipping both count as "seen once". */
export function closeWizard(): void {
  wizardOpen = false
  updateOnboarding({ wizardDone: true, volumeKeysAsked: false })
}

/** Whether the wizard should open by itself on this launch. */
export function shouldAutoOpenWizard(search: string = window.location.search): boolean {
  if (state.wizardDone) return false
  return isTauri || new URLSearchParams(search).get('onboarding') === '1'
}

/** Test hook: back to a fresh install. */
export function resetOnboarding(next: Partial<OnboardingState> = {}): void {
  state = { ...INITIAL, ...next }
  wizardOpen = false
  writePref(KEY, state)
  publish()
}

export function useOnboarding() {
  const current = useSyncExternalStore(
    subscribe,
    () => snapshot,
    () => snapshot,
  )
  return { ...current, update: updateOnboarding, openWizard, closeWizard }
}
