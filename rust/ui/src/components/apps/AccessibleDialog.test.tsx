import { fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { AccessibleDialog } from './AccessibleDialog'

describe('AccessibleDialog', () => {
  it('Escape closes only the newest of two open dialogs', async () => {
    const user = userEvent.setup()
    const [closeSetup, closeNotice] = [vi.fn(), vi.fn()]
    const setup = <AccessibleDialog title="Setup" onClose={closeSetup} />
    const { rerender } = render(setup)
    rerender(
      <>
        {setup}
        <AccessibleDialog title="Notice" onClose={closeNotice} />
      </>,
    )
    await user.keyboard('{Escape}')
    expect(closeNotice).toHaveBeenCalledOnce()
    expect(closeSetup).not.toHaveBeenCalled()

    rerender(setup)
    await user.keyboard('{Escape}')
    expect(closeSetup).toHaveBeenCalledOnce()
  })

  it('stays open when a list inside it takes the Escape', () => {
    const close = vi.fn()
    render(
      <AccessibleDialog title="Route" onClose={close}>
        <button type="button" onKeyDown={(event) => event.preventDefault()}>
          Open list
        </button>
      </AccessibleDialog>,
    )
    fireEvent.keyDown(screen.getByRole('button', { name: 'Open list' }), { key: 'Escape' })
    expect(close).not.toHaveBeenCalled()
  })

  it('keeps Tab inside when the focus is on the dialog itself or behind it', async () => {
    const user = userEvent.setup()
    render(
      <>
        <button type="button">Behind</button>
        <AccessibleDialog title="Route" onClose={vi.fn()} footer={<button>Save</button>} />
      </>,
    )
    screen.getByRole('dialog').focus()
    await user.tab({ shift: true })
    expect(screen.getByRole('button', { name: 'Save' })).toHaveFocus()

    screen.getByRole('button', { name: 'Behind' }).focus()
    await user.tab()
    expect(screen.getByRole('button', { name: 'Close dialog' })).toHaveFocus()
  })
})
