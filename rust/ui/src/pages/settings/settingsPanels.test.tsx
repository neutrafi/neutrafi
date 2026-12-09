import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import { resetHostMock } from '@/lib/hostApi'
import { resetMockBackend } from '@/lib/mock'
import { duplicateProfile, deleteBlockedReason, uniqueProfileId } from '@/lib/profileManage'
import { seedProfiles } from '@/lib/profiles'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { AboutPanel } from './AboutPanel'
import { GeneralPanel } from './GeneralPanel'
import { HudPanel } from './HudPanel'
import { PluginPanel, hasPluginConflict } from './PluginPanel'
import { PrivacyPanel } from './PrivacyPanel'
import { SettingsPage } from '@/pages/SettingsPage'

describe('settings panels', () => {
  beforeEach(() => {
    resetMockBackend()
    resetHostMock()
    window.localStorage.clear()
    window.history.replaceState({}, '', '/')
  })

  it('every section renders with no "designed, not built" text or doc paths', async () => {
    const user = userEvent.setup()
    render(
      <AppearanceProvider>
        <SettingsPage />
      </AppearanceProvider>,
    )
    for (const label of [
      'General',
      'Shortcuts',
      'HUD',
      'Plugin',
      'Permissions',
      'Privacy',
      'About',
    ]) {
      await user.click(screen.getByRole('button', { name: label }))
      expect(await screen.findByTestId(`settings-${label.toLowerCase()}`)).toBeInTheDocument()
      expect(document.body.textContent).not.toMatch(/designed, not built|docs\/product|SCREENS\.md/)
    }
  })

  it('About shows the version and licence', async () => {
    render(<AboutPanel />)
    expect(await screen.findByTestId('about-version')).toHaveTextContent('0.1.0')
    expect(screen.getByTestId('about-licence')).toHaveTextContent('AGPL-3.0-only')
    expect(screen.getByTestId('about-third-party').children.length).toBeGreaterThan(0)
  })

  it('HUD describes the compact bar and no unavailable note', () => {
    render(<HudPanel />)
    expect(screen.getByTestId('hud-style')).toHaveTextContent('Compact bar')
    expect(screen.queryByText(/not available/)).toBeNull()
    expect(screen.queryByRole('radio')).toBeNull()
  })

  it('Privacy asks for confirmation before clearing measurement data', async () => {
    const user = userEvent.setup()
    window.localStorage.setItem(
      'neutrafi.survey.recordings.v1',
      JSON.stringify({ s1: [{ handle: 'h' }] }),
    )
    render(<PrivacyPanel />)
    const clear = await screen.findByRole('button', { name: 'Clear measurement data' })
    await waitFor(() => expect(clear).toBeEnabled())
    await user.click(clear)
    expect(screen.getByTestId('privacy-confirm')).toBeInTheDocument()
    expect(window.localStorage.getItem('neutrafi.survey.recordings.v1')).not.toBeNull()
    await user.click(screen.getByRole('button', { name: 'Delete recordings' }))
    expect(await screen.findByTestId('privacy-cleared')).toBeInTheDocument()
    expect(window.localStorage.getItem('neutrafi.survey.recordings.v1')).toBeNull()
  })

  it('Re-measure reminder stores the chosen period and reads it back', async () => {
    const user = userEvent.setup()
    const view = render(<GeneralPanel />)
    expect(
      screen.getByText('A reminder to measure your room again. Off never reminds you.'),
    ).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '3 months' })).toHaveAttribute('aria-pressed', 'true')
    await user.click(screen.getByRole('button', { name: '6 months' }))
    expect(window.localStorage.getItem('neutrafi.reminderMonths')).toBe('6')
    expect(screen.getByRole('button', { name: '6 months' })).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('button', { name: '3 months' })).toHaveAttribute(
      'aria-pressed',
      'false',
    )
    view.unmount()
    render(<GeneralPanel />)
    expect(screen.getByRole('button', { name: '6 months' })).toHaveAttribute('aria-pressed', 'true')
  })

  it('Plugin lists installed formats from the preview scan', async () => {
    window.history.replaceState({}, '', '/?mockPlugin=vst3')
    render(<PluginPanel />)
    expect(await screen.findByTestId('plugin-format-VST3')).toHaveTextContent('Installed')
    expect(screen.getByTestId('plugin-format-CLAP')).toHaveTextContent('Not installed')
    expect(screen.queryByTestId('plugin-conflict')).not.toBeInTheDocument()
  })

  it('conflict rule needs both systemwide correction and an installed plugin', () => {
    const none = { platform: 'x', installed: [], scannedPaths: [] }
    const some = {
      platform: 'x',
      installed: [{ format: 'CLAP' as const, path: 'p', scope: 'user' as const }],
      scannedPaths: [],
    }
    expect(hasPluginConflict(true, some)).toBe(true)
    expect(hasPluginConflict(false, some)).toBe(false)
    expect(hasPluginConflict(true, none)).toBe(false)
    expect(hasPluginConflict(true, null)).toBe(false)
  })
})

describe('profile management helpers', () => {
  it('makes unique valid ids', () => {
    expect(uniqueProfileId('Studio room copy', [])).toBe('studio-room-copy')
    expect(uniqueProfileId('a', ['a', 'a-2'])).toBe('a-3')
    expect(uniqueProfileId('!!!', [])).toBe('profile')
    expect(uniqueProfileId('x'.repeat(100), []).length).toBe(64)
  })

  it('duplicates under a new id and name without touching the source', () => {
    const [studio] = seedProfiles()
    const copy = duplicateProfile(studio, ['studio-room', 'flat'])
    expect(copy.id).toBe('studio-room-copy')
    expect(copy.name).toBe('Studio room copy')
    expect(studio.id).toBe('studio-room')
  })

  it('blocks deleting the active or last profile', () => {
    expect(deleteBlockedReason('a', 'a', 2)).toMatch(/Switch/)
    expect(deleteBlockedReason('a', 'b', 1)).toMatch(/last/)
    expect(deleteBlockedReason('a', 'b', 2)).toBeNull()
  })
})
