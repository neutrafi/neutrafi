import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defaultSettings } from './eq'
import { EqHistory, type EqEdit } from './eqHistory'
import type { GlobalEq } from '../types'

const eq = (preampDb: number): GlobalEq => ({ ...defaultSettings(), preampDb })
const drag = (press: number, field = 'gainDb'): EqEdit => ({
  control: 'graph:0',
  field,
  press,
  held: true,
})
const wheel = (press: number, field = 'q'): EqEdit => ({ ...drag(press, field), held: false })

describe('EqHistory', () => {
  let history: EqHistory
  let now: number
  /** The preamp after each undo, back to the start. */
  const undoAll = (from: number) => {
    const seen: number[] = []
    let current = eq(from)
    for (;;) {
      const step = history.step('out', 'undo', { eq: current, entryId: null })
      if (!step) return seen
      current = step.eq
      seen.push(current.preampDb)
    }
  }

  beforeEach(() => {
    history = new EqHistory()
    now = 0
    vi.spyOn(performance, 'now').mockImplementation(() => now)
  })

  it('makes one step of a drag, however long it takes and whatever it changes', () => {
    history.change('out', eq(0), eq(-1), drag(1, 'frequencyHz,gainDb'))
    now = 5000
    history.change('out', eq(-1), eq(-2), drag(1, 'frequencyHz'))
    history.change('out', eq(-2), eq(-3), drag(2))
    expect(undoAll(-3)).toEqual([-2, 0])
  })

  it('makes one step of a wheel burst, apart from the drag before it', () => {
    history.change('out', eq(0), eq(-1), drag(1))
    history.change('out', eq(-1), eq(-2), wheel(1))
    now = 500
    history.change('out', eq(-2), eq(-3), wheel(1))
    now = 1000
    history.change('out', eq(-3), eq(-4), wheel(1))
    now = 2000
    history.change('out', eq(-4), eq(-5), wheel(1))
    history.change('out', eq(-5), eq(-6), wheel(1, 'gainDb'))
    expect(undoAll(-6)).toEqual([-5, -4, -1, 0])
  })

  it('never joins edits without a control, such as adding a band', () => {
    history.change('out', eq(0), eq(-1), null)
    history.change('out', eq(-1), eq(-2), null)
    expect(undoAll(-2)).toEqual([-1, 0])
  })

  it('keeps no step for a drag that ends where it began', () => {
    history.change('out', eq(0), eq(-1), drag(1))
    history.change('out', eq(-1), eq(0), drag(1))
    expect(history.can('out')).toEqual({ undo: false, redo: false })
  })

  it('goes forward again until the next edit', () => {
    history.change('out', eq(0), eq(-1), null)
    history.step('out', 'undo', { eq: eq(-1), entryId: null })
    expect(history.can('out')).toEqual({ undo: false, redo: true })
    history.change('out', eq(0), eq(0), null)
    expect(history.step('out', 'redo', { eq: eq(0), entryId: null })).toEqual({ eq: eq(-1) })
    history.step('out', 'undo', { eq: eq(-1), entryId: null })
    history.change('out', eq(0), eq(-2), null)
    expect(history.can('out')).toEqual({ undo: true, redo: false })
  })

  it('brings the library entry back only with the step that changed it', () => {
    history.replace('out', { eq: eq(0), entryId: 'eq-1' }, { eq: eq(-1), entryId: 'eq-2' })
    history.change('out', eq(-1), eq(-2), null)
    // Saved as another entry meanwhile, which is no step.
    const now = { eq: eq(-2), entryId: 'eq-3' }
    expect(history.step('out', 'undo', now)).toEqual({ eq: eq(-1) })
    expect(history.step('out', 'undo', { eq: eq(-1), entryId: 'eq-3' })).toEqual({
      eq: eq(0),
      entryId: 'eq-1',
    })
    expect(history.step('out', 'redo', { eq: eq(0), entryId: 'eq-1' })).toEqual({
      eq: eq(-1),
      entryId: 'eq-3',
    })
  })

  it('starts again after a change from elsewhere, for that output only', () => {
    history.change('out', eq(0), eq(-1.1), null)
    history.change('other', eq(0), eq(-4), null)
    // The engine answers with 32-bit numbers.
    history.sync('out', eq(Math.fround(-1.1)))
    expect(history.can('out').undo).toBe(true)
    history.sync('out', eq(-9))
    expect(history.can('out')).toEqual({ undo: false, redo: false })
    expect(history.can('other').undo).toBe(true)
  })

  it('keeps the last hundred steps', () => {
    for (let step = 0; step < 120; step += 1) history.change('out', eq(-step), eq(-step - 1), null)
    const steps = undoAll(-120)
    expect(steps).toHaveLength(100)
    expect(steps.at(-1)).toBe(-20)
  })
})
