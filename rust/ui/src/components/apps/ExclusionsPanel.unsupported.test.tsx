import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { AppsState } from '@/lib/appsApi'
import { ExclusionsPanel } from './ExclusionsPanel'

const state: AppsState = {
  platform: 'mac',
  permission: 'granted',
  processingEnabled: true,
  duckingEnabled: false,
  duckLevel: 35,
  apps: [],
  hiddenApps: [],
  exclusions: [],
  capabilities: {
    perAppVolume: false,
    perAppMute: false,
    listProcesses: true,
    exclusions: false,
    exclusionsApplied: false,
    ducking: false,
    activityMeter: false,
    systemMixer: false,
    maxLevel: 100,
    detail: 'Excluding an app from the live tap needs macOS 14.4 or newer.',
  },
}

describe('ExclusionsPanel unsupported host', () => {
  it('disables adding exclusions when the host cannot apply them', () => {
    render(<ExclusionsPanel state={state} onState={vi.fn()} onToast={vi.fn()} />)
    expect(screen.getByRole('textbox', { name: 'Exclusion identifier' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Logic Pro' })).toBeDisabled()
  })
})
