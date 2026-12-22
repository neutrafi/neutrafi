import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import App from '@/App'
import * as api from '@/lib/api'
import { resetMockBackend } from '@/lib/mock'
import { COMPARE_NOTE_KEY } from './ComparePage'

async function openCheck(card: 'Open Compare' | 'Open Translation Check') {
  render(<App />)
  fireEvent.click(await screen.findByRole('tab', { name: 'Check' }))
  fireEvent.click(await screen.findByRole('button', { name: card }))
}

async function backendCheck() {
  return (await api.checkGet()).settings
}

describe('Check tab wiring', () => {
  beforeEach(async () => {
    resetMockBackend()
    window.history.replaceState(null, '', '/')
    await api.startAudio()
  })

  it('shows only the live note, no stage controls, while audio is off', async () => {
    await api.stopAudio()
    await openCheck('Open Compare')
    // The shared snapshot may be stale until the mount refresh lands.
    await waitFor(() =>
      expect(screen.getByTestId('check-live-note')).toHaveTextContent(
        'System audio is not running through Neutrafi',
      ),
    )
    expect(screen.queryByRole('switch', { name: 'Mono' })).toBeNull()
    expect(screen.queryByTestId('bypass-button')).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'Check' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Open Translation Check' }))
    expect(await screen.findByTestId('check-live-note')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /^Laptop/ })).toBeNull()
    expect((await backendCheck()).device).toBeNull()
  })

  it('Compare drives mono and solo on the stage and the header says so', async () => {
    await openCheck('Open Compare')
    fireEvent.click(await screen.findByRole('switch', { name: 'Mono' }))
    await waitFor(async () => expect((await backendCheck()).mix).toBe('mono'))
    expect(await screen.findByTestId('check-badge')).toHaveTextContent('Check · Mono')

    fireEvent.click(screen.getByRole('button', { name: 'L' }))
    await waitFor(async () => expect((await backendCheck()).mix).toBe('left'))
    expect(screen.getByRole('switch', { name: 'Mono' })).not.toBeChecked()
    expect(screen.getByTestId('check-badge')).toHaveTextContent('Check · Solo L')

    fireEvent.click(screen.getByRole('switch', { name: 'Reference level' }))
    await waitFor(async () => expect((await backendCheck()).offsetDb).toBe(-10))

    // Leaving the screen ends the override.
    fireEvent.click(screen.getByRole('button', { name: 'Check' }))
    await waitFor(async () => expect((await api.checkGet()).active).toBe(false))
    await waitFor(() => expect(screen.queryByTestId('check-badge')).toBeNull())
  })

  it('Compare A/B takes out the correction and leaves the EQ on', async () => {
    await openCheck('Open Compare')
    const bypass = await screen.findByTestId('bypass-button')
    fireEvent.pointerDown(bypass)
    await waitFor(async () =>
      expect(await api.getCorrection()).toMatchObject({ bypassed: true, eqHeard: true }),
    )
    fireEvent.pointerUp(bypass)
    await waitFor(async () => expect((await api.getCorrection()).bypassed).toBe(false))

    // Away from the screen a bypass takes out the EQ as well.
    fireEvent.click(screen.getByRole('tab', { name: 'Home' }))
    fireEvent.pointerDown(await screen.findByTestId('bypass-button'))
    await waitFor(async () =>
      expect(await api.getCorrection()).toMatchObject({ bypassed: true, eqHeard: false }),
    )
  })

  it('leaving Compare ends a bypass held there', async () => {
    await openCheck('Open Compare')
    await screen.findByTestId('bypass-button')
    fireEvent.keyDown(window, { key: 'b' })
    await waitFor(async () => expect((await api.getCorrection()).bypassed).toBe(true))
    fireEvent.click(screen.getByRole('button', { name: 'Check' }))
    await waitFor(async () => expect((await api.getCorrection()).bypassed).toBe(false))
  })

  it('keeps the Compare note locally and can clear it', async () => {
    localStorage.removeItem(COMPARE_NOTE_KEY)
    await openCheck('Open Compare')
    const note = await screen.findByLabelText('Check note')
    fireEvent.change(note, { target: { value: 'Warm bass, thin highs' } })
    expect(JSON.parse(localStorage.getItem(COMPARE_NOTE_KEY) ?? '""')).toBe('Warm bass, thin highs')
    fireEvent.click(screen.getByRole('button', { name: 'Check' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Open Compare' }))
    expect(screen.getByLabelText('Check note')).toHaveValue('Warm bass, thin highs')

    fireEvent.change(screen.getByLabelText('Check note'), { target: { value: '' } })
    fireEvent.click(screen.getByRole('button', { name: 'Check' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Open Compare' }))
    expect(screen.getByLabelText('Check note')).toHaveValue('')
  })

  it('Translation plays the active device, cycles, and clears on exit', async () => {
    await openCheck('Open Translation Check')
    await waitFor(async () =>
      expect((await backendCheck()).device).toEqual({ kind: 'builtIn', id: 'laptop' }),
    )
    fireEvent.click(await screen.findByRole('button', { name: /^Phone/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Next' }))
    await waitFor(async () =>
      expect((await backendCheck()).device).toEqual({ kind: 'builtIn', id: 'phone' }),
    )
    expect(await screen.findByTestId('check-badge')).toHaveTextContent('Check · Phone')

    fireEvent.click(screen.getByRole('button', { name: 'Exit' }))
    await waitFor(async () => expect((await api.checkGet()).active).toBe(false))
  })

  it('plays a chosen filter file and drops one the importer rejects', async () => {
    await openCheck('Open Translation Check')
    const input = await screen.findByTestId('translation-file')
    const good = new File(['Filter 1: ON PK Fc 1000 Hz Gain 3 dB Q 1\n'], 'speaker.txt')
    fireEvent.change(input, { target: { files: [good] } })
    await waitFor(async () =>
      expect((await backendCheck()).device).toMatchObject({ kind: 'file', name: 'speaker.txt' }),
    )
    expect(screen.getByTestId('check-badge')).toHaveTextContent('Check · speaker.txt')

    const bad = new File(['not a filter list\n'], 'bad.txt')
    fireEvent.change(input, { target: { files: [bad] } })
    expect(await screen.findByText(/Equalizer APO commands/)).toBeInTheDocument()
    await waitFor(() => expect(screen.getByText('No file chosen')).toBeInTheDocument())
  })
})
