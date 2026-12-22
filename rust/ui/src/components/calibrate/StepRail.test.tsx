import { render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { StepRail } from './StepRail'

afterEach(() => vi.restoreAllMocks())

it('scrolls the list sideways to the current step and leaves the page alone', () => {
  // The list shows 0 to 300; the current step sits at 500 to 560.
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    return (this.tagName === 'OL' ? { left: 0, right: 300 } : { left: 500, right: 560 }) as DOMRect
  })
  const page = vi.fn()
  Element.prototype.scrollIntoView = page
  render(<StepRail currentIndex={7} maxVisitedIndex={7} onSelect={vi.fn()} />)
  expect(screen.getByTestId('survey-step-rail').scrollLeft).toBe(260)
  expect(page).not.toHaveBeenCalled()
})
