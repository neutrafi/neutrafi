import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ExclusionsPanel } from './ExclusionsPanel'
import type { AppsState } from '@/lib/appsApi'

function appsState(overrides: Partial<AppsState> = {}): AppsState {
  return {
    platform: 'mac',
    processingEnabled: true,
    duckingEnabled: true,
    duckLevel: 35,
    apps: [],
    hiddenApps: [],
    exclusions: [
      { id: 'ex-ableton', name: 'Ableton Live', identifier: 'com.ableton.live', status: 'applied' },
      {
        id: 'ex-reaper',
        name: 'REAPER',
        identifier: 'com.cockos.reaper',
        status: 'not-running',
      },
    ],
    capabilities: {
      perAppVolume: false,
      perAppMute: false,
      listProcesses: true,
      exclusions: true,
      exclusionsApplied: true,
      ducking: false,
      activityMeter: false,
      systemMixer: false,
      maxLevel: 100,
      detail: 'exclusions applied by the live tap',
    },
    ...overrides,
  }
}

describe('ExclusionsPanel status', () => {
  it('shows per-app applied and not-running status instead of a saved-only note', () => {
    render(<ExclusionsPanel state={appsState()} onState={vi.fn()} onToast={vi.fn()} />)
    expect(screen.getByTestId('exclusion-status-ex-ableton')).toHaveTextContent('Applied')
    expect(screen.getByTestId('exclusion-status-ex-reaper')).toHaveTextContent('App not running')
    expect(screen.queryByText(/Saved, not applied/i)).not.toBeInTheDocument()
    expect(screen.getByText(/excluded as soon as it starts/i)).toBeInTheDocument()
  })

  it('falls back to unsupported when the host cannot apply exclusions', () => {
    const state = appsState({
      capabilities: {
        perAppVolume: false,
        perAppMute: false,
        listProcesses: true,
        exclusions: false,
        exclusionsApplied: false,
        ducking: false,
        activityMeter: false,
        systemMixer: false,
        maxLevel: 200,
        detail: 'Excluding an app from the live tap needs macOS 14.4 or newer.',
      },
      exclusions: [
        {
          id: 'ex-reaper',
          name: 'REAPER',
          identifier: 'com.cockos.reaper',
          status: 'unsupported',
        },
      ],
    })
    render(<ExclusionsPanel state={state} onState={vi.fn()} onToast={vi.fn()} />)
    expect(screen.getByTestId('exclusion-status-ex-reaper')).toHaveTextContent('Unsupported')
    const note = screen.getByText(/Excluding an app from the live tap needs macOS 14.4/i)
    expect(note).toBeInTheDocument()
    expect(screen.getByText('Exclusions are not applied on this macOS')).toBeInTheDocument()
  })

  it('keeps the platform explanation when exclusions are not supported at all', () => {
    const state = appsState({ platform: 'win', exclusions: [], capabilities: undefined })
    render(<ExclusionsPanel state={state} onState={vi.fn()} onToast={vi.fn()} />)
    expect(screen.getByText('No exclusions')).toBeInTheDocument()
    expect(screen.getByText(/cannot leave out single apps on Windows/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Exclude' })).toBeDisabled()
  })
})
