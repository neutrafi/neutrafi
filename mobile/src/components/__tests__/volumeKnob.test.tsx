import { act } from 'react'
import { createRoot, type TestInstance } from 'test-renderer'

import { VolumeKnob } from '../VolumeKnob'

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

function nodes(
  root: ReturnType<typeof createRoot>,
): Array<Exclude<TestInstance['children'][number], string>> {
  const out: Array<Exclude<TestInstance['children'][number], string>> = []
  const walk = (node: TestInstance) => {
    for (const child of node.children) {
      if (typeof child === 'string') continue
      out.push(child as Exclude<TestInstance['children'][number], string>)
      walk(child as TestInstance)
    }
  }
  walk(root.container as unknown as TestInstance)
  return out
}

function mount(value: number, onChange: (next: number) => void, disabled: boolean) {
  const root = createRoot()
  act(() => {
    root.render(<VolumeKnob value={value} onChange={onChange} disabled={disabled} />)
  })
  return root
}

/** Sends touches to the dial that is on screen now. */
function toucher(root: ReturnType<typeof createRoot>) {
  return (name: string, y: number, previous: number, time: number) => {
    const knob = nodes(root).find((node) => node.props.accessibilityLabel === 'Volume')
    ;(knob!.props[name] as (event: unknown) => void)({
      nativeEvent: {},
      touchHistory: {
        indexOfSingleActiveTouch: 0,
        mostRecentTimeStamp: time,
        numberActiveTouches: 1,
        touchBank: [
          {
            touchActive: true,
            currentPageX: 0,
            currentPageY: y,
            currentTimeStamp: time,
            previousPageX: 0,
            previousPageY: previous,
            previousTimeStamp: time - 16,
          },
        ],
      },
    })
  }
}

describe('VolumeKnob', () => {
  it('starts a drag at the shown level when the desktop did not take the last one', () => {
    jest.useFakeTimers()
    const onChange = jest.fn()
    const root = mount(30, onChange, false)
    const touch = toucher(root)
    act(() => {
      touch('onResponderGrant', 0, 0, 1)
      for (let move = 1; move <= 60; move += 1) {
        touch('onResponderMove', -4 * move, -4 * (move - 1), 1 + move * 16)
        jest.advanceTimersByTime(16)
      }
      touch('onResponderRelease', -240, -240, 1_000)
      jest.advanceTimersByTime(1_000)
    })
    onChange.mockClear()
    act(() => {
      touch('onResponderGrant', 0, 0, 5_000)
      touch('onResponderMove', -2, 0, 5_016)
      jest.advanceTimersByTime(1_000)
    })
    expect(onChange.mock.calls).toEqual([[31]])
    act(() => root.unmount())
    jest.useRealTimers()
  })

  it('is one element for a screen reader, beside the two buttons', () => {
    const root = mount(50, jest.fn(), false)
    const dial = nodes(root).find((node) => node.props.accessibilityLabel === 'Volume')!
    expect(dial.props.accessible).toBe(true)
    // iOS hides what is inside an accessible element.
    const inside: unknown[] = []
    const walk = (node: TestInstance) => {
      for (const child of node.children) {
        if (typeof child === 'string') continue
        inside.push(child.props.accessibilityLabel)
        walk(child as TestInstance)
      }
    }
    walk(dial as unknown as TestInstance)
    expect(inside).not.toContain('Volume up')
    expect(nodes(root).some((node) => node.props.accessibilityLabel === 'Volume up')).toBe(true)
    act(() => root.unmount())
  })

  it('steps with an accessibility action and ignores actions while disabled', () => {
    const onChange = jest.fn()
    const root = mount(50, onChange, false)
    const knob = nodes(root).find((node) => node.props.accessibilityLabel === 'Volume')
    expect(knob?.props.accessibilityState).toMatchObject({ disabled: false })
    act(() => {
      ;(knob!.props.onAccessibilityAction as (event: unknown) => void)({
        nativeEvent: { actionName: 'increment' },
      })
    })
    expect(onChange).toHaveBeenCalledWith(51)

    onChange.mockClear()
    const disabled = mount(50, onChange, true)
    const disabledKnob = nodes(disabled).find((node) => node.props.accessibilityLabel === 'Volume')
    expect(disabledKnob?.props.accessibilityState).toMatchObject({ disabled: true })
    act(() => {
      ;(disabledKnob!.props.onAccessibilityAction as (event: unknown) => void)({
        nativeEvent: { actionName: 'increment' },
      })
    })
    expect(onChange).not.toHaveBeenCalled()
  })

  it('sends a fast drag no faster than the desktop takes it, and its last value', () => {
    jest.useFakeTimers()
    const onChange = jest.fn()
    const root = mount(10, onChange, false)
    const knob = nodes(root).find((node) => node.props.accessibilityLabel === 'Volume')
    const touch = (name: string, y: number, time: number) =>
      (knob!.props[name] as (event: unknown) => void)({
        nativeEvent: {},
        touchHistory: {
          indexOfSingleActiveTouch: 0,
          mostRecentTimeStamp: time,
          numberActiveTouches: 1,
          touchBank: [
            {
              touchActive: true,
              currentPageX: 0,
              currentPageY: y,
              currentTimeStamp: time,
              previousPageX: 0,
              previousPageY: y + 160 / 120,
              previousTimeStamp: time - 16,
            },
          ],
        },
      })
    act(() => {
      touch('onResponderGrant', 0, 1)
      // Two seconds of a screen that reports 60 moves a second, up by 160 points.
      for (let move = 1; move <= 120; move += 1) {
        touch('onResponderMove', (-160 * move) / 120, 1 + move * 16)
        jest.advanceTimersByTime(16)
      }
      touch('onResponderRelease', -160, 2_000)
      jest.advanceTimersByTime(1_000)
    })
    // The desktop refuses more than 40 at once and 20 a second.
    expect(onChange.mock.calls.length).toBeLessThanOrEqual(40)
    expect(onChange.mock.calls.length).toBeGreaterThan(20)
    expect(onChange).toHaveBeenLastCalledWith(90)
    act(() => root.unmount())
    jest.useRealTimers()
  })
})
