import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { mockCommandNames } from './index'

// src/lib/mock -> rust/ui -> rust
const UI = join(__dirname, '..', '..', '..')

/**
 * Desktop commands the browser mock deliberately does not answer, with the reason.
 * Remove an entry when its command gets a mock, or the stale check fails.
 */
const EXEMPT: Record<string, string> = {
  window_chrome_state: 'desktop window frame; the preview reads ?frame= instead',
  snap_picker_set_rect: 'native Windows snap picker; the UI calls it only in Tauri',
  capture_release_handles: 'frees desktop-side recordings; the browser preview keeps none',
  tray_close_notice_seen: 'desktop tray notice; the browser preview has no tray',
  tray_close_notice_accept: 'desktop tray notice; the browser preview has no tray',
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

/** Commands answered by the switches in the mock modules (`mockInvoke` and its domain helpers). */
function switchCommands(): string[] {
  return readdirSync(__dirname)
    .filter((file) => file.endsWith('.ts') && !file.endsWith('.test.ts'))
    .flatMap((file) => {
      const source = readFileSync(join(__dirname, file), 'utf8')
      return [...source.matchAll(/case '([a-z0-9_]+)':/g)].map((match) => match[1])
    })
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
