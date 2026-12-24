import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { getConfig } from '@/lib/configApi'

import { mockSetConfigProblem, resetMockBackend, resetHostMock } from '@/lib/mock'
import { loadReminderMonths } from '@/lib/reminder'
import { duplicateProfile, deleteBlockedReason, uniqueProfileId } from '@/lib/profileManage'
import { seedProfiles } from '@/lib/profiles'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { AboutPanel } from './AboutPanel'
import { GeneralPanel } from './GeneralPanel'
import { HudPanel } from './HudPanel'
import { PluginPanel, hasPluginConflict } from './PluginPanel'
import { PermissionsPanel } from './PermissionsPanel'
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
      expect(document.body.textContent).not.toMatch(/designed, not built/)
    }
  })

  it('About shows the version and licence', async () => {
    render(<AboutPanel />)
    expect(await screen.findByTestId('about-version')).toHaveTextContent('0.1.0')
    expect(screen.getByTestId('about-licence')).toHaveTextContent('AGPL-3.0-only')
    expect(screen.getByTestId('about-third-party').children.length).toBeGreaterThan(0)
  })

  it('Permissions on Linux: no microphone prompt, and live correction is available', async () => {
    window.history.replaceState({}, '', '/?platform=linux')
    render(<PermissionsPanel />)
    expect(await screen.findByTestId('permission-system-audio')).toBeInTheDocument()
    await waitFor(() =>
      expect(screen.getByTestId('permission-system-audio')).toHaveTextContent(
        'Not applicable on this system',
      ),
    )
    expect(screen.getByTestId('permission-system-audio').parentElement).toHaveTextContent(
      'Linux does not ask for system audio access.',
    )
    expect(screen.getByTestId('permission-microphone').parentElement).toHaveTextContent(
      'Linux does not ask for microphone access.',
    )
    expect(screen.queryByRole('button', { name: 'Allow microphone' })).not.toBeInTheDocument()
    expect(screen.queryByText(/asks the first time/)).not.toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('HUD describes the compact bar and turns the OSD off', async () => {
    const user = userEvent.setup()
    render(<HudPanel />)
    expect(screen.getByTestId('hud-style')).toHaveTextContent('Compact bar')
    expect(screen.queryByText(/not available/)).toBeNull()
    expect(screen.queryByRole('radio')).toBeNull()
    const toggle = screen.getByTestId('osd-switch')
    await waitFor(() => expect(toggle).toBeEnabled())
    expect(toggle).toHaveAttribute('aria-checked', 'true')
    await user.click(toggle)
    await waitFor(() => expect(toggle).toHaveAttribute('aria-checked', 'false'))
    const stored = JSON.parse(window.localStorage.getItem('neutrafi.mock.config.v1') ?? '{}')
    expect(stored.hud?.osd).toBe(false)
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
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '3 months' })).toHaveAttribute(
        'aria-pressed',
        'true',
      ),
    )
    await user.click(screen.getByRole('button', { name: '6 months' }))
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '6 months' })).toHaveAttribute(
        'aria-pressed',
        'true',
      ),
    )
    await waitFor(async () => expect(await loadReminderMonths()).toBe(6))
    expect(window.localStorage.getItem('neutrafi.reminderMonths')).toBeNull()
    expect(screen.getByRole('button', { name: '3 months' })).toHaveAttribute(
      'aria-pressed',
      'false',
    )
    view.unmount()
    render(<GeneralPanel />)
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '6 months' })).toHaveAttribute(
        'aria-pressed',
        'true',
      ),
    )
  })

  it('shows the error beside the reminder choice when the file is invalid', async () => {
    const user = userEvent.setup()
    mockSetConfigProblem({
      code: 'config.invalid',
      message: 'Line 4, `reminder_months = 2`: must be 0 (off), 1, 3 or 6.',
      line: 4,
      key: 'general.reminder_months',
    })
    render(<GeneralPanel />)
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '3 months' })).toHaveAttribute(
        'aria-pressed',
        'true',
      ),
    )
    await user.click(screen.getByRole('button', { name: '6 months' }))
    expect(await screen.findByTestId('reminder-save-error')).toHaveTextContent(
      'Line 4, `reminder_months = 2`: must be 0 (off), 1, 3 or 6.',
    )
    expect(screen.getByRole('button', { name: '6 months' })).toHaveAttribute(
      'aria-pressed',
      'false',
    )
  })

  it('General says why system audio did not start', async () => {
    const idle = await api.audioStatus()
    const status = vi.spyOn(api, 'audioStatus')
    status.mockResolvedValue({ ...idle, running: false, startError: 'No default output.' })
    render(<GeneralPanel />)
    expect(await screen.findByText('No default output.')).toBeInTheDocument()
    status.mockRestore()
  })

  it('General shows the config file path, Open and a file error with its line', async () => {
    mockSetConfigProblem({
      code: 'config.invalid',
      message: '`appearance.contrast` must be between 0 and 100.',
      line: 4,
      key: 'appearance.contrast',
    })
    render(<GeneralPanel />)
    expect(await screen.findByTestId('config-path')).toHaveTextContent('config.toml')
    expect(screen.getByTestId('open-config-file')).toHaveTextContent('Open')
    expect(await screen.findByTestId('config-error')).toHaveTextContent(
      'Line 4: `appearance.contrast` must be between 0 and 100.',
    )
  })

  it('Appearance changes save to the config file and load back from it', async () => {
    const user = userEvent.setup()
    render(
      <AppearanceProvider>
        <SettingsPage />
      </AppearanceProvider>,
    )
    await waitFor(async () => {
      expect((await getConfig()).config.appearance.theme).toBe('system')
    })
    await user.click(screen.getByRole('button', { name: /^Dark$/ }))
    await user.click(screen.getByRole('button', { name: 'Amber accent' }))
    await waitFor(async () => {
      const saved = (await getConfig()).config.appearance
      expect(saved.theme).toBe('dark')
      expect(saved.accent).toBe('#C76A00')
    })
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe('dark'))
  })

  it('shows the accent in the hex field after a typed colour gives way to a preset', async () => {
    const user = userEvent.setup()
    render(
      <AppearanceProvider>
        <SettingsPage />
      </AppearanceProvider>,
    )
    const hex = screen.getByRole('textbox', { name: 'Custom accent hex' })
    await user.clear(hex)
    await user.type(hex, '#123456')
    await user.click(screen.getByRole('button', { name: 'Amber accent' }))
    expect(hex).toHaveValue('#C76A00')
  })

  it('Appearance title bar and window buttons save and disable buttons for System', async () => {
    const user = userEvent.setup()
    render(
      <AppearanceProvider>
        <SettingsPage />
      </AppearanceProvider>,
    )
    await waitFor(async () => {
      expect((await getConfig()).config.window).toEqual({ title_bar: 'neutrafi', buttons: 'auto' })
    })
    const titleBarRow = within(screen.getByRole('group', { name: 'Title bar' }))
    const buttonsRow = within(screen.getByRole('group', { name: 'Window buttons' }))
    expect(titleBarRow.getByRole('button', { name: 'Neutrafi' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    expect(buttonsRow.getByRole('button', { name: 'Automatic' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    await user.click(buttonsRow.getByRole('button', { name: 'Left' }))
    await waitFor(async () => {
      expect((await getConfig()).config.window.buttons).toBe('left')
    })
    await user.click(titleBarRow.getByRole('button', { name: 'System' }))
    await waitFor(async () => {
      const saved = (await getConfig()).config.window
      expect(saved.title_bar).toBe('system')
      expect(saved.buttons).toBe('left')
    })
    expect(buttonsRow.getByRole('button', { name: 'Left' })).toBeDisabled()
    expect(buttonsRow.getByRole('button', { name: 'Automatic' })).toBeDisabled()
    expect(
      screen.getByText('Your system title bar draws the window buttons, so this choice is off.'),
    ).toBeInTheDocument()
    expect(buttonsRow.getByRole('button', { name: 'Right' })).toBeDisabled()
    await user.click(titleBarRow.getByRole('button', { name: 'Neutrafi' }))
    await waitFor(async () => {
      expect((await getConfig()).config.window.title_bar).toBe('neutrafi')
    })
    expect(buttonsRow.getByRole('button', { name: 'Left' })).toBeEnabled()
    await user.click(buttonsRow.getByRole('button', { name: 'Right' }))
    await waitFor(async () => {
      expect((await getConfig()).config.window.buttons).toBe('right')
    })
  })

  it('Plugin lists installed formats from the preview scan', async () => {
    window.history.replaceState({}, '', '/?mockPlugin=vst3')
    render(<PluginPanel />)
    expect(await screen.findByTestId('plugin-format-VST3')).toHaveTextContent('Installed')
    expect(screen.getByTestId('plugin-format-CLAP')).toHaveTextContent('Not installed')
    expect(screen.queryByTestId('plugin-conflict')).not.toBeInTheDocument()
  })

  it('conflict rule needs both Neutrafi on and an installed plugin', () => {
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

  it('blocks deleting only Flat, which outputs without a correction use', () => {
    expect(deleteBlockedReason('flat')).toMatch(/cannot be deleted/)
    expect(deleteBlockedReason('studio-room')).toBeNull()
  })
})

describe('Appearance transparency without native glass', () => {
  it('disables the slider and says window glass needs the desktop app', async () => {
    render(
      <AppearanceProvider>
        <SettingsPage />
      </AppearanceProvider>,
    )
    expect(await screen.findByTestId('transparency-slider')).toBeDisabled()
    expect(
      screen.getByText(
        'Window glass needs the desktop app on macOS or Windows; this window stays solid.',
      ),
    ).toBeInTheDocument()
  })
})
