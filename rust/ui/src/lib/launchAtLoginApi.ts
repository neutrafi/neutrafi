import { call, isTauri } from './api'

export interface LaunchAtLoginStatus {
  value: boolean
  error: string | null
}

export const LAUNCH_AT_LOGIN_EVENT = 'launch_at_login://changed'

export function getLaunchAtLoginStatus(): Promise<LaunchAtLoginStatus> {
  return call<LaunchAtLoginStatus>('launch_at_login_status')
}

export function setLaunchAtLogin(enabled: boolean): Promise<LaunchAtLoginStatus> {
  return call<LaunchAtLoginStatus>('launch_at_login_set', { enabled })
}

export async function subscribeLaunchAtLoginChanges(
  onChange: (status: LaunchAtLoginStatus) => void,
): Promise<() => void> {
  if (!isTauri) return () => {}
  try {
    const { listen } = await import('@tauri-apps/api/event')
    return await listen<LaunchAtLoginStatus>(LAUNCH_AT_LOGIN_EVENT, (event) =>
      onChange(event.payload),
    )
  } catch {
    return () => {}
  }
}
