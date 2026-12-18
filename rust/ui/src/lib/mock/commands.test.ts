import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { mockCommandNames } from './index'

// src/lib/mock -> rust/ui -> rust
const UI = join(__dirname, '..', '..', '..')

/**
 * Desktop commands the browser mock does not answer yet. Each is a gap, not a
 * design choice: remove the entry when its mock lands, or the stale check fails.
 */
const EXEMPT: Record<string, string> = {
  window_chrome_state: 'not mocked yet',
  snap_picker_set_rect: 'not mocked yet',
  make_band: 'not mocked yet',
  measure_list_inputs: 'not mocked yet',
  measure_permission_status: 'not mocked yet',
  measure_default_output: 'not mocked yet',
  measure_level_check: 'not mocked yet',
  measure_start: 'not mocked yet',
  measure_cancel: 'not mocked yet',
  room_phone_level_check: 'not mocked yet',
  volume_step: 'not mocked yet',
  volume_toggle_mute: 'not mocked yet',
}

/** Command names in `generate_handler![...]`, last path segment only. */
function desktopCommands(): string[] {
  const source = readFileSync(join(UI, '..', 'apps', 'desktop', 'src', 'main.rs'), 'utf8')
  const start = source.indexOf('generate_handler![')
  const block = source.slice(start, source.indexOf('])', start))
  return block
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith('#') && !line.startsWith('generate_handler'))
    .map((line) => line.replace(/,$/, '').split('::').pop() ?? '')
}

/** Commands answered by the switch in mock/index.ts. */
function switchCommands(): string[] {
  const source = readFileSync(join(__dirname, 'index.ts'), 'utf8')
  return [...source.matchAll(/case '([a-z0-9_]+)':/g)].map((match) => match[1])
}

describe('browser mock coverage', () => {
  const mocked = new Set([...switchCommands(), ...mockCommandNames()])
  const desktop = desktopCommands()

  it('reads the desktop command list', () => {
    expect(desktop.length).toBeGreaterThan(100)
  })

  it('every desktop command is mocked or listed as exempt', () => {
    const uncovered = desktop.filter((name) => !mocked.has(name) && !(name in EXEMPT))
    expect(uncovered, 'add a mock in rust/ui/src/lib/mock or an EXEMPT entry').toEqual([])
  })

  it('no exempt entry is already mocked or missing from the desktop', () => {
    const stale = Object.keys(EXEMPT).filter((name) => mocked.has(name) || !desktop.includes(name))
    expect(stale, 'remove these from EXEMPT').toEqual([])
  })
})
