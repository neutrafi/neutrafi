import { AppState } from 'react-native'

/** Call `handler` whenever the app returns to the foreground. */
export function onAppForeground(handler: () => void): () => void {
  const subscription = AppState.addEventListener('change', (state) => {
    if (state === 'active') handler()
  })
  return () => subscription.remove()
}

/** Whether the app is in the background now. */
export function inBackground(): boolean {
  return AppState.currentState === 'background'
}

/** Call `handler` whenever the app goes to the background. */
export function onAppBackground(handler: () => void): () => void {
  const subscription = AppState.addEventListener('change', (state) => {
    if (state === 'background') handler()
  })
  return () => subscription.remove()
}
