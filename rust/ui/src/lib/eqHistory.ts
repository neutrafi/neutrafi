import type { GlobalEq } from '../types'

/** What the editor held, with the library entry only where the step changed that too. */
export interface EqStep {
  eq: GlobalEq
  entryId?: string | null
}

/** Where an edit came from, to tell one drag or one wheel burst from the next. */
export interface EqEdit {
  /** The control that was moved, such as `preamp` or `graph:2`. */
  control: string
  /** What it changed, such as `q`. A drag may change several things in turn. */
  field: string
  /** Number of the last press of a pointer, and whether it is still down. */
  press: number
  held: boolean
}

interface Steps {
  past: EqStep[]
  future: EqStep[]
  /** The EQ after the last step. */
  present: GlobalEq
}

/** Steps kept for each output. */
const MAX_STEPS = 100
/** Wheel turns and key presses closer together than this are one step. */
const BURST_MS = 700

/** The engine keeps 32-bit numbers, so a typed 1234.5678 comes back a little different. */
function sameSound(left: GlobalEq, right: GlobalEq): boolean {
  const key = (eq: GlobalEq) =>
    JSON.stringify(eq, (_, value: unknown) =>
      typeof value === 'number' ? Math.fround(value) : value,
    )
  return key(left) === key(right)
}

/** Undo and redo of the EQ, for each output on its own. Lives as long as the window. */
export class EqHistory {
  private readonly outputs = new Map<string, Steps>()
  private last: (EqEdit & { output: string; at: number }) | null = null

  can(output: string): { undo: boolean; redo: boolean } {
    const steps = this.outputs.get(output)
    return { undo: Boolean(steps?.past.length), redo: Boolean(steps?.future.length) }
  }

  /** An edit in the editor. With a null `edit` it is a step of its own. */
  change(output: string, before: GlobalEq, after: GlobalEq, edit: EqEdit | null): void {
    if (sameSound(before, after)) return
    const steps = this.outputs.get(output)
    const at = performance.now()
    if (steps && edit && this.continues(output, edit, at)) {
      steps.present = after
      this.last = { ...edit, output, at }
      // Back where it began, so there is nothing to undo.
      const began = steps.past.at(-1)
      if (began && sameSound(began.eq, after)) {
        steps.past.pop()
        this.last = null
      }
      return
    }
    this.add(output, { eq: before }, after)
    this.last = edit && { ...edit, output, at }
  }

  /** Another EQ took the place of the one in the editor: a load, an import, a reset. */
  replace(output: string, before: Required<EqStep>, after: Required<EqStep>): void {
    const entryKept = before.entryId === after.entryId
    if (entryKept && sameSound(before.eq, after.eq)) return
    this.add(output, entryKept ? { eq: before.eq } : before, after.eq)
    this.last = null
  }

  /** Go one step back or forward from `now`, or return null when there is none. */
  step(output: string, direction: 'undo' | 'redo', now: Required<EqStep>): EqStep | null {
    const steps = this.outputs.get(output)
    if (!steps) return null
    const [from, to] =
      direction === 'undo' ? [steps.past, steps.future] : [steps.future, steps.past]
    const step = from.pop()
    if (!step) return null
    to.push(step.entryId === undefined ? { eq: now.eq } : now)
    steps.present = step.eq
    this.last = null
    return step
  }

  /**
   * The output has this EQ now. When that is not what the last step left, it was
   * changed somewhere else, and going back would undo that change unseen or bring
   * back a mix of both. So the history of that output starts again.
   */
  sync(output: string, eq: GlobalEq): void {
    const steps = this.outputs.get(output)
    if (steps && !sameSound(steps.present, eq)) this.outputs.delete(output)
  }

  private add(output: string, step: EqStep, present: GlobalEq): void {
    const past = this.outputs.get(output)?.past ?? []
    this.outputs.set(output, { past: [...past, step].slice(-MAX_STEPS), future: [], present })
  }

  private continues(output: string, edit: EqEdit, at: number): boolean {
    const { last } = this
    return (
      last !== null &&
      last.output === output &&
      last.control === edit.control &&
      last.press === edit.press &&
      last.held === edit.held &&
      (edit.held || (last.field === edit.field && at - last.at < BURST_MS))
    )
  }
}
