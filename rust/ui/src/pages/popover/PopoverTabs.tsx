import { useRef, type KeyboardEvent } from 'react'
import { cn } from '@/lib/utils'

export type PopoverTab = 'sound' | 'apps' | 'device'

const TABS: ReadonlyArray<{ id: PopoverTab; label: string }> = [
  { id: 'sound', label: 'Sound' },
  { id: 'apps', label: 'Apps' },
  { id: 'device', label: 'Device' },
]

/**
 * The popover's three tabs. Same pattern as the app's TabBar: a tablist with
 * roving focus, where the arrow keys, Home and End move and select a tab.
 */
export function PopoverTabs({
  active,
  onChange,
  className,
}: {
  active: PopoverTab
  onChange: (tab: PopoverTab) => void
  className?: string
}) {
  const refs = useRef<Array<HTMLButtonElement | null>>([])

  const move = (index: number) => {
    const next = (index + TABS.length) % TABS.length
    onChange(TABS[next].id)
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
        move(TABS.length - 1)
        break
      default:
        break
    }
  }

  return (
    <div
      role="tablist"
      aria-label="Popover sections"
      className={cn('nf-tablist nf-control', className)}
    >
      {TABS.map((tab, index) => {
        const selected = tab.id === active
        return (
          <button
            key={tab.id}
            ref={(node) => {
              refs.current[index] = node
            }}
            id={`popover-tab-${tab.id}`}
            type="button"
            role="tab"
            aria-selected={selected}
            aria-controls="popover-tabpanel"
            tabIndex={selected ? 0 : -1}
            className="nf-tab flex-1 justify-center"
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
