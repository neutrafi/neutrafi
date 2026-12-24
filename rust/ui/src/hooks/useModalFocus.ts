import { useEffect, useRef, type RefObject } from 'react'

const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'

/** Open dialogs, the newest last. Only that one reads the keyboard. */
const openDialogs: HTMLElement[] = []

/**
 * Keyboard and focus of a modal dialog: Escape closes it, Tab cycles inside it,
 * focus returns to the invoking control on unmount, and the background scroll
 * is locked while it is open. Nothing happens while `active` is false.
 */
export function useModalFocus(
  dialogRef: RefObject<HTMLDivElement | null>,
  onClose: () => void,
  active = true,
) {
  const closeRef = useRef(onClose)
  const previousFocus = useRef<HTMLElement | null>(null)

  useEffect(() => {
    closeRef.current = onClose
  }, [onClose])

  useEffect(() => {
    if (!active) return
    previousFocus.current = document.activeElement as HTMLElement | null
    const dialog = dialogRef.current
    const preferred = dialog?.querySelector<HTMLElement>('[data-autofocus]')
    const first = dialog?.querySelector<HTMLElement>(FOCUSABLE)
    ;(preferred ?? first)?.focus()

    const previousOverflow = document.body.style.overflow
    document.body.style.overflow = 'hidden'
    return () => {
      document.body.style.overflow = previousOverflow
      previousFocus.current?.focus()
    }
  }, [active, dialogRef])

  useEffect(() => {
    const dialog = dialogRef.current
    if (!active || !dialog) return
    openDialogs.push(dialog)
    const onKeyDown = (event: KeyboardEvent) => {
      // An open list inside the dialog takes its own Escape.
      if (openDialogs.at(-1) !== dialog || event.defaultPrevented) return
      if (event.key === 'Escape') {
        event.preventDefault()
        closeRef.current()
        return
      }
      if (event.key !== 'Tab') return
      const focusable = dialog.querySelectorAll<HTMLElement>(FOCUSABLE)
      if (focusable.length === 0) {
        event.preventDefault()
        dialog.focus()
        return
      }
      const first = focusable[0]
      const last = focusable[focusable.length - 1]
      const { activeElement } = document
      // The dialog itself, or anything behind it, counts as the edge.
      const outside = activeElement === dialog || !dialog.contains(activeElement)
      if (event.shiftKey && (outside || activeElement === first)) {
        event.preventDefault()
        last.focus()
      } else if (!event.shiftKey && (outside || activeElement === last)) {
        event.preventDefault()
        first.focus()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
      openDialogs.splice(openDialogs.indexOf(dialog), 1)
      // The control to go back to may have left the dialog below in the meantime.
      if (document.activeElement === document.body) openDialogs.at(-1)?.focus()
    }
  }, [active, dialogRef])

  // A control that goes away when it is pressed, such as Rename, takes the focus with it.
  useEffect(() => {
    const dialog = dialogRef.current
    if (!active || !dialog) return
    const observer = new MutationObserver(() => {
      if (openDialogs.at(-1) !== dialog || document.activeElement !== document.body) return
      ;(dialog.querySelector<HTMLElement>('[data-autofocus]') ?? dialog).focus()
    })
    observer.observe(dialog, { childList: true, subtree: true })
    return () => observer.disconnect()
  }, [active, dialogRef])
}
