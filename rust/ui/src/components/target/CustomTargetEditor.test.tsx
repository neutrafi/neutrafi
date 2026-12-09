import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as roomApi from '@/lib/roomApi'
import { DEFAULT_ROOM_TARGET } from '@/lib/roomTargets'
import type { RoomTarget } from '@/types'
import { CustomTargetEditor } from './CustomTargetEditor'

function renderEditor(onSave = vi.fn(async () => {}), base: RoomTarget = DEFAULT_ROOM_TARGET) {
  const onCancel = vi.fn()
  render(
    <AppearanceProvider>
      <CustomTargetEditor
        base={base}
        baseName="Living-room warm"
        onSave={onSave}
        onCancel={onCancel}
      />
    </AppearanceProvider>,
  )
  return { onSave, onCancel }
}

function labels(): string[] {
  return screen
    .getAllByTestId('custom-target-point')
    .map((point) => point.getAttribute('aria-label') ?? '')
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('CustomTargetEditor', () => {
  it('starts from the card with the board copy', async () => {
    renderEditor()
    expect(await screen.findAllByTestId('custom-target-point')).toHaveLength(8)
    expect(screen.getByText('Based on Living-room warm')).toBeInTheDocument()
    expect(screen.getByText('1/3 octave')).toBeInTheDocument()
    expect(
      screen.getByText('Drag a point to move it. Double-click the line to add one.'),
    ).toBeInTheDocument()
    expect(
      screen.getByText('Saved targets appear in the menu bar and on the phone.'),
    ).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Reset to Living-room warm' })).toBeEnabled()
    expect(labels()[2]).toMatch(/^120 Hz, /)
  })

  it('imports a REW file and shows parser errors inline', async () => {
    renderEditor()
    await screen.findAllByTestId('custom-target-point')
    const input = screen.getByTestId('custom-target-file')
    const file = new File(['* house\n20 6\n1000 0\n20000 -3\n'], 'Warm house.txt', {
      type: 'text/plain',
    })
    await userEvent.upload(input, file)
    await waitFor(() =>
      expect(labels()).toEqual(['20 Hz, +6.0 dB', '1 kHz, 0.0 dB', '20 kHz, −3.0 dB']),
    )
    expect(screen.getByRole('textbox', { name: 'Name' })).toHaveValue('Warm house')

    await userEvent.upload(input, new File(['20 6\n1000 0\nnope\n'], 'bad.txt'))
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not import: line 3 is not a frequency and gain pair',
    )
    expect(labels()).toHaveLength(3)
  })

  it('moves points by keyboard and drag, adds one, and resets', async () => {
    renderEditor()
    const points = await screen.findAllByTestId('custom-target-point')
    const before = Number(points[2].getAttribute('aria-valuenow'))
    fireEvent.keyDown(points[2], { key: 'ArrowUp' })
    expect(
      Number(screen.getAllByTestId('custom-target-point')[2].getAttribute('aria-valuenow')),
    ).toBeCloseTo(before + 0.5, 6)
    expect(screen.getByTestId('custom-target-cursor')).toHaveTextContent(/^120 Hz · /)
    fireEvent.keyDown(screen.getAllByTestId('custom-target-point')[2], { key: 'ArrowDown' })
    fireEvent.keyDown(screen.getAllByTestId('custom-target-point')[2], { key: 'ArrowDown' })
    expect(
      Number(screen.getAllByTestId('custom-target-point')[2].getAttribute('aria-valuenow')),
    ).toBeCloseTo(before - 0.5, 6)

    // Drag to the top of the plot: the gain stops at +12 dB.
    const overlay = screen.getByRole('group', { name: 'Curve points' })
    fireEvent.pointerDown(screen.getAllByTestId('custom-target-point')[4], { pointerId: 1 })
    fireEvent.pointerMove(overlay, { pointerId: 1, clientX: 400, clientY: 0 })
    fireEvent.pointerUp(overlay, { pointerId: 1 })
    expect(screen.getAllByTestId('custom-target-point')[4]).toHaveAttribute('aria-valuenow', '12')

    fireEvent.doubleClick(overlay, { clientX: 600, clientY: 100 })
    expect(screen.getAllByTestId('custom-target-point')).toHaveLength(9)

    await userEvent.click(screen.getByRole('button', { name: 'Reset to Living-room warm' }))
    expect(screen.getAllByTestId('custom-target-point')).toHaveLength(8)
    expect(
      Number(screen.getAllByTestId('custom-target-point')[2].getAttribute('aria-valuenow')),
    ).toBeCloseTo(before, 6)
  })

  it('saves the custom curve on the base target under a name', async () => {
    const { onSave } = renderEditor(
      vi.fn(async () => {}),
      {
        ...DEFAULT_ROOM_TARGET,
        preset: 'relaxed',
        dialogue: true,
      },
    )
    await screen.findAllByTestId('custom-target-point')
    const save = screen.getByRole('button', { name: 'Save target' })
    expect(save).toBeDisabled()
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'Late room')
    await userEvent.click(save)
    expect(onSave).toHaveBeenCalledTimes(1)
    const [name, target] = onSave.mock.calls[0] as unknown as [string, RoomTarget]
    expect(name).toBe('Late room')
    expect(target.preset).toBe('relaxed')
    expect(target.dialogue).toBe(true)
    expect(target.custom?.points).toHaveLength(8)
  })

  it('shows a save error and exports REW text', async () => {
    const { onSave } = renderEditor(
      vi.fn(async () => {
        throw new Error('A room keeps at most 16 saved targets.')
      }),
    )
    await screen.findAllByTestId('custom-target-point')
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'Mine')
    await userEvent.click(screen.getByRole('button', { name: 'Save target' }))
    expect(onSave).toHaveBeenCalled()
    expect(await screen.findByRole('alert')).toHaveTextContent('at most 16 saved targets')

    const exportCurve = vi.spyOn(roomApi, 'roomTargetExportCurve')
    const createObjectURL = vi.fn(() => 'blob:curve')
    const revokeObjectURL = vi.fn()
    Object.assign(URL, { createObjectURL, revokeObjectURL })
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {})
    await userEvent.click(screen.getByRole('button', { name: 'Export' }))
    await waitFor(() => expect(click).toHaveBeenCalled())
    expect(exportCurve).toHaveBeenCalledWith({ points: expect.any(Array) })
    const link = click.mock.contexts[0] as HTMLAnchorElement
    expect(link.download).toBe('Mine.txt')
    expect(revokeObjectURL).toHaveBeenCalledWith('blob:curve')
  })
})
