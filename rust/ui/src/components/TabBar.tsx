import { useEffect, useRef, type KeyboardEvent } from 'react'
import { osFromUserAgent } from '@/lib/theme'
import { cn } from '@/lib/utils'

export type AppTabId = 'home' | 'calibrate' | 'sound' | 'check' | 'apps' | 'outputs' | 'settings'

export interface AppTab {
  id: AppTabId
  label: string
}

export const APP_TABS: ReadonlyArray<AppTab> = [
  { id: 'home', label: 'Home' },
  { id: 'calibrate', label: 'Calibrate' },
  { id: 'sound', label: 'EQ' },
  { id: 'check', label: 'Check' },
  { id: 'apps', label: 'Apps' },
  { id: 'outputs', label: 'Outputs' },
  { id: 'settings', label: 'Settings' },
]

interface TabBarProps {
  active: AppTabId
  onChange: (id: AppTabId) => void
  className?: string
  idPrefix?: string
}

export function TabBar({ active, onChange, className, idPrefix = 'app' }: TabBarProps) {
  const refs = useRef<Array<HTMLButtonElement | null>>([])
  // With large text the tabs scroll; the gear, a link or a phone can open one out of sight.
  useEffect(() => {
    const index = APP_TABS.findIndex((tab) => tab.id === active)
    refs.current[index]?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' })
  }, [active])
  const move = (index: number) => {
    const next = (index + APP_TABS.length) % APP_TABS.length
    const tab = APP_TABS[next]
    onChange(tab.id)
    refs.current[next]?.focus()
  }

  const onKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    switch (event.key) {
      case 'ArrowRight':
      case 'ArrowDown':
        event.preventDefault()
        move(index + 1)
        break
      case 'ArrowLeft':
      case 'ArrowUp':
        event.preventDefault()
        move(index - 1)
        break
      case 'Home':
        event.preventDefault()
        move(0)
        break
      case 'End':
        event.preventDefault()
        move(APP_TABS.length - 1)
        break
      default:
        break
    }
  }

  return (
    <div className={cn('nf-tablist nf-control', className)} role="tablist" aria-label="Sections">
      {APP_TABS.map((tab, index) => {
        const selected = tab.id === active
        return (
          <button
            key={tab.id}
            ref={(node) => {
              refs.current[index] = node
            }}
            id={`${idPrefix}-tab-${tab.id}`}
            type="button"
            role="tab"
            aria-selected={selected}
            aria-controls="main-content"
            tabIndex={selected ? 0 : -1}
            title={`${tab.label} (${osFromUserAgent(navigator.userAgent) === 'mac' ? '⌘' : 'Ctrl+'}${index + 1})`}
            className="nf-tab"
            onClick={() => onChange(tab.id)}
            onKeyDown={(event) => onKeyDown(event, index)}
          >
            {tab.label}
          </button>
        )
      })}
    </div>
  )
}
