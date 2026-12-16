import { isTauri, invokeReal } from './api'

const icons = new Map<string, Promise<string | null>>()

export function getAppIcon(identifier: string, name: string): Promise<string | null> {
  if (!isTauri || !identifier) return Promise.resolve(null)
  const cached = icons.get(identifier)
  if (cached) return cached
  const request = invokeReal<string | null>('app_icon', { identifier, name }).then(
    (value) => (typeof value === 'string' && value ? value : null),
    () => null,
  )
  icons.set(identifier, request)
  // Ask again next time: Windows finds an icon only while the app runs.
  void request.then((value) => {
    if (value === null) icons.delete(identifier)
  })
  return request
}

/** Clear the per-window cache; used by tests. */
export function resetAppIconCache(): void {
  icons.clear()
}
