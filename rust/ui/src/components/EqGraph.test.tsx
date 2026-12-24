import { act, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from './AppearanceProvider'
import { EqGraph } from './EqGraph'
import { defaultBand, defaultUiState } from '../lib/eq'
import type { ParametricBand } from '../types'

function gesture(type: string, target: Element, scale: number) {
  const event = new Event(type, { bubbles: true, cancelable: true })
  Object.assign(event, { scale })
  fireEvent(target, event)
}

/** The graph is 800 × 300 px, so 1 dB is 6.9 px. */
function placeGraph() {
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
}

describe('EqGraph pinch', () => {
  afterEach(() => vi.restoreAllMocks())

  it('scales Q from the gesture start and applies the final scale on gestureend', () => {
    placeGraph()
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

describe('EqGraph edits', () => {
  const onCommit = vi.fn()

  /** The graph with one band that follows its previews, as the EQ page does. */
  function Graph({ band }: { band: Partial<ParametricBand> }) {
    const [current, setCurrent] = useState<ParametricBand>({ ...defaultBand(), ...band })
    const settings = defaultUiState().settings
    settings.parametric.bands = [current]
    return (
      <AppearanceProvider>
        <EqGraph
          settings={settings}
          response={[]}
          selected={null}
          onSelect={() => {}}
          onPreview={(_index, patch) => setCurrent((previous) => ({ ...previous, ...patch }))}
          onCommit={onCommit}
          onAdd={() => {}}
          onRemove={() => {}}
        />
        <output data-testid="band">{JSON.stringify(current)}</output>
      </AppearanceProvider>
    )
  }

  const node = () => screen.getByTestId('eq-node-0')
  const shown = () => JSON.parse(screen.getByTestId('band').textContent) as ParametricBand
  const at = (clientX: number, clientY: number, altKey = false) => ({
    pointerId: 1,
    clientX,
    clientY,
    altKey,
  })
  /** One pointer move, drawn. */
  async function move(...to: Parameters<typeof at>) {
    fireEvent.pointerMove(node(), at(...to))
    await act(() => new Promise((resolve) => requestAnimationFrame(() => resolve(undefined))))
  }

  beforeEach(() => {
    placeGraph()
    onCommit.mockReset()
  })
  afterEach(() => vi.restoreAllMocks())

  it('sends the last wheel or drag edit when the graph goes away', async () => {
    const wheel = render(<Graph band={{ q: 1 }} />)
    fireEvent.wheel(node(), { deltaY: -200 })
    expect(shown().q).toBeGreaterThan(1)
    expect(onCommit).not.toHaveBeenCalled()
    wheel.unmount()
    expect(onCommit).toHaveBeenCalledTimes(1)

    const drag = render(<Graph band={{ gainDb: 0 }} />)
    fireEvent.pointerDown(node(), at(400, 150))
    await move(400, 120)
    drag.unmount()
    expect(onCommit).toHaveBeenCalledTimes(2)

    render(<Graph band={{}} />).unmount()
    expect(onCommit).toHaveBeenCalledTimes(2)
  })

  it('leaves a value outside the graph as it is until the pointer moves it', async () => {
    const low = render(<Graph band={{ frequencyHz: 1234.5, gainDb: -22 }} />)
    fireEvent.pointerDown(node(), at(400, 250))
    await move(430, 250)
    expect(shown().gainDb).toBe(-22)
    expect(shown().frequencyHz).toBeGreaterThan(1235)
    // One pixel is 0.15 dB, not the way to the edge of the graph.
    await move(430, 249)
    expect(shown().gainDb).toBeCloseTo(-21.9, 1)
    await move(430, 299)
    expect(shown().gainDb).toBe(-22)
    low.unmount()

    render(<Graph band={{ frequencyHz: 15, gainDb: 0 }} />)
    fireEvent.pointerDown(node(), at(40, 150))
    await move(40, 120)
    expect(shown().frequencyHz).toBe(15)
    expect(shown().gainDb).toBeCloseTo(4.4, 1)
    // A band inside the graph still stops at its edge.
    await move(40, -900)
    expect(shown().gainDb).toBe(18)
  })

  it('does not jump when Alt is pressed or released in the middle of a drag', async () => {
    render(<Graph band={{ frequencyHz: 1000, gainDb: 0, q: 1 }} />)
    fireEvent.pointerDown(node(), at(400, 150))
    await move(400, 90)
    const gainDb = shown().gainDb
    expect(gainDb).toBeCloseTo(8.7, 1)
    await move(400, 90, true)
    expect(shown()).toMatchObject({ q: 1, gainDb })
    await move(400, 30, true)
    expect(shown()).toMatchObject({ q: 2, gainDb })
    await move(400, 30)
    expect(shown()).toMatchObject({ q: 2, gainDb })
    await move(400, 37)
    expect(shown().gainDb).toBeCloseTo(gainDb - 1, 0)
  })
})
