import { AppState } from 'react-native'

/** Call `handler` whenever the app returns to the foreground. */
export function onAppForeground(handler: () => void): () => void {
  const subscription = AppState.addEventListener('change', (state) => {
    if (state === 'active') handler()
  })
  return () => subscription.remove()
}
