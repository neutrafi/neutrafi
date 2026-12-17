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
      'EQ',
      'Check',
      'Apps',
      'Outputs',
      'Settings',
    ])
  })

  it('shows Command shortcuts on macOS and Ctrl shortcuts on Linux and Windows', () => {
    const original = navigator.userAgent
    const setAgent = (value: string) =>
      Object.defineProperty(navigator, 'userAgent', { value, configurable: true })
    setAgent('Mozilla/5.0 (Macintosh; Intel Mac OS X 14_2)')
    const { unmount } = render(<TabBar active="home" onChange={() => {}} />)
    expect(screen.getByRole('tab', { name: 'Home' })).toHaveAttribute('title', 'Home (⌘1)')
    unmount()
    setAgent('Mozilla/5.0 (X11; Linux x86_64)')
    const linux = render(<TabBar active="home" onChange={() => {}} />)
    expect(screen.getByRole('tab', { name: 'Home' })).toHaveAttribute('title', 'Home (Ctrl+1)')
    expect(screen.getByRole('tab', { name: 'Settings' })).toHaveAttribute(
      'title',
      'Settings (Ctrl+7)',
    )
    linux.unmount()
    setAgent('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')
    render(<TabBar active="home" onChange={() => {}} />)
    expect(screen.getByRole('tab', { name: 'Home' })).toHaveAttribute('title', 'Home (Ctrl+1)')
    setAgent(original)
  })

  it('calls onChange when a tab is clicked', () => {
    const onChange = vi.fn()
    render(<TabBar active="home" onChange={onChange} />)
    fireEvent.click(screen.getByRole('tab', { name: 'EQ' }))
    expect(onChange).toHaveBeenCalledWith('sound')
  })
})
