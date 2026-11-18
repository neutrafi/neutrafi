import { fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { APP_TABS, TabBar, type AppTabId } from './TabBar'

describe('TabBar', () => {
  it('uses a roving tabindex and aria-selected', () => {
    render(<TabBar active="home" onChange={() => {}} />)
    const home = screen.getByRole('tab', { name: 'Home' })
    expect(home).toHaveAttribute('aria-selected', 'true')
    expect(home).toHaveAttribute('tabindex', '0')
    expect(screen.getByRole('tab', { name: 'Calibrate' })).toHaveAttribute('tabindex', '-1')
    expect(screen.getAllByRole('tab')).toHaveLength(APP_TABS.length)
  })

  it('moves selection and focus with arrow keys', () => {
    function Harness() {
      const [active, setActive] = useState<AppTabId>('home')
      return <TabBar active={active} onChange={setActive} />
    }
    render(<Harness />)
    const home = screen.getByRole('tab', { name: 'Home' })
    home.focus()
    fireEvent.keyDown(home, { key: 'ArrowRight' })
    expect(screen.getByRole('tab', { name: 'Calibrate' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('tab', { name: 'Calibrate' })).toHaveFocus()
    fireEvent.keyDown(screen.getByRole('tab', { name: 'Calibrate' }), { key: 'End' })
    expect(screen.getByRole('tab', { name: 'Settings' })).toHaveAttribute('aria-selected', 'true')
    fireEvent.keyDown(screen.getByRole('tab', { name: 'Settings' }), { key: 'Home' })
    expect(screen.getByRole('tab', { name: 'Home' })).toHaveAttribute('aria-selected', 'true')
  })

  it('renders the seven approved tabs in order', () => {
    render(<TabBar active="home" onChange={() => {}} />)
    expect(screen.getAllByRole('tab').map((tab) => tab.textContent)).toEqual([
      'Home',
      'Calibrate',
      'Sound',
      'Check',
      'Apps',
      'Outputs',
      'Settings',
    ])
  })

  it('calls onChange when a tab is clicked', () => {
    const onChange = vi.fn()
    render(<TabBar active="home" onChange={onChange} />)
    fireEvent.click(screen.getByRole('tab', { name: 'Sound' }))
    expect(onChange).toHaveBeenCalledWith('sound')
  })
})
