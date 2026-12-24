import type { KeyboardEvent } from 'react'

/** `onKeyDown` of a `role="menu"`: the arrow keys, Home and End move between its items. */
export function moveInMenu(event: KeyboardEvent<HTMLElement>): void {
  const items = [
    ...event.currentTarget.querySelectorAll<HTMLElement>('[role^="menuitem"]:not([disabled])'),
  ]
  const at = items.findIndex((item) => item === document.activeElement)
  let next: number
  switch (event.key) {
    case 'ArrowDown':
      next = (at + 1) % items.length
      break
    case 'ArrowUp':
      next = at <= 0 ? -1 : at - 1
      break
    case 'Home':
      next = 0
      break
    case 'End':
      next = -1
      break
    default:
      return
  }
  event.preventDefault()
  items.at(next)?.focus()
}
