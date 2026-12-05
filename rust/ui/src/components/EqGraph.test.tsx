import { fireEvent, render } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from './AppearanceProvider'
import { EqGraph } from './EqGraph'
import { defaultBand, defaultUiState } from '../lib/eq'

function gesture(type: string, target: Element, scale: number) {
  const event = new Event(type, { bubbles: true, cancelable: true })
  Object.assign(event, { scale })
  fireEvent(target, event)
}

describe('EqGraph pinch', () => {
  afterEach(() => vi.restoreAllMocks())

  it('scales Q from the gesture start and applies the final scale on gestureend', () => {
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({
      width: 800,
      height: 300,
      top: 0,
      left: 0,
      right: 800,
      bottom: 300,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    })
    const settings = defaultUiState().settings
    settings.parametric.bands = [{ ...defaultBand(), q: 1 }]
    const onPreview = vi.fn()
    const { container } = render(
      <AppearanceProvider>
        <EqGraph
          settings={settings}
          response={[]}
          selected={null}
          onSelect={() => {}}
          onPreview={onPreview}
          onCommit={() => {}}
          onAdd={() => {}}
          onRemove={() => {}}
        />
      </AppearanceProvider>,
    )
    const node = container.querySelector('[data-band-index="0"]')
    expect(node).not.toBeNull()
    gesture('gesturestart', node!, 1)
    // Intermediate scales wait for the next frame; the end value always lands.
    gesture('gesturechange', node!, 1.2)
    gesture('gesturechange', node!, 1.5)
    gesture('gestureend', node!, 2)
    expect(onPreview).toHaveBeenLastCalledWith(0, { q: 2 })
  })
})
