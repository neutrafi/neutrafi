import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import { MenuButton } from './MenuButton'

it('moves through the items with the arrow keys, Home and End', async () => {
  const user = userEvent.setup()
  const onSelect = vi.fn()
  render(
    <MenuButton
      label="Export EQ"
      items={[
        { label: 'APO', onSelect: vi.fn() },
        { label: 'Off', onSelect: vi.fn(), disabled: true },
        { label: 'CSV', onSelect },
        { label: 'REW', onSelect: vi.fn() },
      ]}
    >
      Export
    </MenuButton>,
  )
  await user.click(screen.getByRole('button', { name: 'Export EQ' }))
  const item = (name: string) => screen.getByRole('menuitem', { name })
  expect(item('APO')).toHaveFocus()
  await user.keyboard('{ArrowDown}')
  expect(item('CSV')).toHaveFocus()
  await user.keyboard('{End}{ArrowDown}')
  expect(item('APO')).toHaveFocus()
  await user.keyboard('{ArrowUp}')
  expect(item('REW')).toHaveFocus()
  await user.keyboard('{Home}{ArrowDown}{Enter}')
  expect(onSelect).toHaveBeenCalledTimes(1)
})
