import { useEffect } from 'react'
import { Redo2, Undo2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { osFromUserAgent } from '@/lib/theme'

/** Fields with text, which have an undo of their own. */
const TEXT_FIELDS = 'textarea, input:not([type="range"], [type="checkbox"], [type="radio"])'

/** What the keys ask for, or null. */
function stepOf(event: KeyboardEvent, mac: boolean): 'undo' | 'redo' | null {
  const [command, other] = mac ? [event.metaKey, event.ctrlKey] : [event.ctrlKey, event.metaKey]
  if (!command || other || event.altKey) return null
  // A keyboard with other letters, such as Cyrillic, has the keys in the same place.
  const key = /^[a-z]$/i.test(event.key) ? `Key${event.key.toUpperCase()}` : event.code
  if (key === 'KeyZ') return event.shiftKey ? 'redo' : 'undo'
  return key === 'KeyY' && !event.shiftKey && !mac ? 'redo' : null
}

/** Undo and Redo for the EQ, with their keys. */
export function UndoButtons({
  canUndo,
  canRedo,
  onUndo,
  onRedo,
}: {
  canUndo: boolean
  canRedo: boolean
  onUndo: () => void
  onRedo: () => void
}) {
  const mac = osFromUserAgent(navigator.userAgent) === 'mac'

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const step = stepOf(event, mac)
      if (!step) return
      if (event.target instanceof Element && event.target.matches(TEXT_FIELDS)) return
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return
      event.preventDefault()
      if (step === 'undo' && canUndo) onUndo()
      if (step === 'redo' && canRedo) onRedo()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  })

  const buttons = [
    {
      label: 'Undo',
      Icon: Undo2,
      can: canUndo,
      run: onUndo,
      keys: mac ? '⌘Z' : 'Ctrl+Z',
      ariaKeys: mac ? 'Meta+Z' : 'Control+Z',
    },
    {
      label: 'Redo',
      Icon: Redo2,
      can: canRedo,
      run: onRedo,
      keys: mac ? '⇧⌘Z' : 'Ctrl+Shift+Z',
      ariaKeys: mac ? 'Shift+Meta+Z' : 'Control+Shift+Z Control+Y',
    },
  ]
  return (
    <div className="flex gap-1" role="group" aria-label="EQ history">
      {buttons.map(({ label, Icon, can, run, keys, ariaKeys }) => (
        // Not `disabled`: the last step would take the focus away from the button.
        <Button
          key={label}
          size="icon"
          variant="secondary"
          className="aria-disabled:opacity-45"
          aria-label={label}
          aria-keyshortcuts={ariaKeys}
          aria-disabled={!can}
          title={can ? `${label} (${keys})` : `Nothing to ${label.toLowerCase()}`}
          onClick={can ? run : undefined}
        >
          <Icon className="h-4 w-4" aria-hidden="true" />
        </Button>
      ))}
    </div>
  )
}
