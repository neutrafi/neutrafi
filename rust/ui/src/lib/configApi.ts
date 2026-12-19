import { call, subscribe } from './api'
import type { ConfigSnapshot } from './configTypes'

const CONFIG_EVENT = 'config://changed'

export type ConfigSection =
  | 'appearance'
  | 'general'
  | 'outputs'
  | 'volume_keys'
  | 'eq'
  | 'apps'
  | 'hud'
  | 'window'
  | 'shortcuts'

/** Read the preferences file, its path and any current problem. */
export function getConfig(): Promise<ConfigSnapshot> {
  return call<ConfigSnapshot>('config_get')
}

/** Update one section of the preferences file. Keeps unrelated user edits. */
export function setConfigSection(section: ConfigSection, value: unknown): Promise<ConfigSnapshot> {
  return call<ConfigSnapshot>('config_set_section', { section, value })
}

/** Open the preferences file in the system editor. */
export function openConfigFile(): Promise<void> {
  return call<void>('config_open')
}

/** Follow outside edits (and saves from other windows) announced by the host. */
export async function subscribeConfigChanges(
  onChange: (snapshot: ConfigSnapshot) => void,
): Promise<() => void> {
  try {
    return await subscribe<ConfigSnapshot>(CONFIG_EVENT, onChange)
  } catch {
    return () => {}
  }
}
