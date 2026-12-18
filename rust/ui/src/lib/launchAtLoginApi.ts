import { call, subscribe } from './api'

export interface LaunchAtLoginStatus {
  value: boolean
  error: string | null
}

const LAUNCH_AT_LOGIN_EVENT = 'launch_at_login://changed'

export function getLaunchAtLoginStatus(): Promise<LaunchAtLoginStatus> {
  return call<LaunchAtLoginStatus>('launch_at_login_status')
}

export function setLaunchAtLogin(enabled: boolean): Promise<LaunchAtLoginStatus> {
  return call<LaunchAtLoginStatus>('launch_at_login_set', { enabled })
}

export async function subscribeLaunchAtLoginChanges(
  onChange: (status: LaunchAtLoginStatus) => void,
): Promise<() => void> {
  try {
    return await subscribe<LaunchAtLoginStatus>(LAUNCH_AT_LOGIN_EVENT, onChange)
  } catch {
    return () => {}
  }
}
