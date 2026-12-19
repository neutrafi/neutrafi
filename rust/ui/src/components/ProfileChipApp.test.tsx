import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ProfileChip } from './ProfileChip'

// The built-in summaries are for the browser preview only; the app shows none.
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  isTauri: true,
}))

describe('ProfileChip in the app', () => {
  it('says no profiles are found and cannot open when the list is empty', () => {
    render(<ProfileChip activeId="" profiles={[]} onSelect={() => {}} />)
    const chip = screen.getByTestId('profile-chip')
    expect(chip).toHaveTextContent('No profiles found')
    expect(chip).toBeDisabled()
    expect(screen.queryByText('Studio room')).toBeNull()
  })

  it('still offers Manage profiles from the main window chip when the list is empty', () => {
    render(<ProfileChip activeId="" profiles={[]} onSelect={() => {}} manageWhenEmpty />)
    const chip = screen.getByTestId('profile-chip')
    expect(chip).toBeEnabled()
    fireEvent.click(chip)
    expect(screen.getByRole('menuitem', { name: 'Manage profiles…' })).toBeInTheDocument()
  })
})
