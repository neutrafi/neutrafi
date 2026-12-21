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

describe('VolumeKnob', () => {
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
})
