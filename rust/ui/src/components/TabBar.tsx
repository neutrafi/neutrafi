import { useRef, type KeyboardEvent } from 'react'
import { cn } from '@/lib/utils'

export type AppTabId = 'home' | 'calibrate' | 'sound' | 'check' | 'apps' | 'outputs' | 'settings'

export interface AppTab {
  id: AppTabId
  label: string
  shortcut: string
}

export const APP_TABS: ReadonlyArray<AppTab> = [
  { id: 'home', label: 'Home', shortcut: '⌘1' },
  { id: 'calibrate', label: 'Calibrate', shortcut: '⌘2' },
  { id: 'sound', label: 'Sound', shortcut: '⌘3' },
  { id: 'check', label: 'Check', shortcut: '⌘4' },
  { id: 'apps', label: 'Apps', shortcut: '⌘5' },
  { id: 'outputs', label: 'Outputs', shortcut: '⌘6' },
  { id: 'settings', label: 'Settings', shortcut: '⌘7' },
]

interface TabBarProps {
  active: AppTabId
  onChange: (id: AppTabId) => void
  className?: string
  idPrefix?: string
}

export function TabBar({ active, onChange, className, idPrefix = 'app' }: TabBarProps) {
  const refs = useRef<Array<HTMLButtonElement | null>>([])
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
    <div className={cn('nf-tablist', className)} role="tablist" aria-label="Sections">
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
            title={`${tab.label} (${tab.shortcut})`}
            className="nf-tab"
            onClick={() => onChange(tab.id)}
            onKeyDown={(event) => onKeyDown(event, index)}
          >
            {tab.label}
          </button>
        )
      })}
      <span className="ml-auto hidden shrink-0 items-center pr-1 lg:flex" aria-hidden="true">
        <span className="nf-keycap">⌘1–7</span>
      </span>
    </div>
  )
}
