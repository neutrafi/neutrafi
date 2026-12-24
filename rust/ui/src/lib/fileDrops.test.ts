import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import { refuseStrayFileDrops } from './fileDrops'

function drag(type: string, types: string[], from: Element = document.body) {
  const event = new Event(type, { bubbles: true, cancelable: true })
  Object.assign(event, { dataTransfer: { types, dropEffect: 'copy' } })
  from.dispatchEvent(event)
  return event as DragEvent
}

describe('refuseStrayFileDrops', () => {
  const zone = document.createElement('div')

  beforeAll(() => {
    refuseStrayFileDrops()
    document.body.append(zone)
    zone.addEventListener('dragover', (event) => event.preventDefault())
  })
  afterAll(() => zone.remove())

  it.each(['dragover', 'drop'])(
    'keeps the page when a file is dropped beside a zone: %s',
    (type) => {
      const event = drag(type, ['Files'])
      expect(event.defaultPrevented).toBe(true)
      expect(event.dataTransfer?.dropEffect).toBe('none')
    },
  )

  it('leaves drop zones and dragged text alone', () => {
    expect(drag('dragover', ['Files'], zone).dataTransfer?.dropEffect).toBe('copy')
    expect(drag('drop', ['text/plain']).defaultPrevented).toBe(false)
  })
})
