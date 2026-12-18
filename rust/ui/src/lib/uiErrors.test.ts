import { afterEach, describe, expect, it, vi } from 'vitest'
import { call } from './api'
import { describeError, installUiErrorHandlers, reportUiError } from './uiErrors'

vi.mock('./api', () => ({ call: vi.fn(() => Promise.resolve(undefined)) }))

const sent = () => vi.mocked(call).mock.calls.filter(([name]) => name === 'log_ui_error')

afterEach(() => {
  vi.mocked(call).mockClear()
})

describe('describeError', () => {
  it('reads messages from errors, strings and plain values', () => {
    expect(describeError(new Error('boom'))).toBe('boom')
    expect(describeError('plain')).toBe('plain')
    expect(describeError({ code: 7 })).toBe('{"code":7}')
  })
})

describe('installUiErrorHandlers', () => {
  it('sends uncaught exceptions to the log command', () => {
    const target = new EventTarget() as unknown as Window
    installUiErrorHandlers(target)
    const error = new Error('render exploded')
    target.dispatchEvent(new ErrorEvent('error', { message: 'Uncaught', error }))
    expect(sent()).toEqual([
      [
        'log_ui_error',
        {
          report: expect.objectContaining({
            kind: 'error',
            message: 'render exploded',
            stack: error.stack,
          }),
        },
      ],
    ])
  })

  it('sends unhandled rejections with their reason', () => {
    const target = new EventTarget() as unknown as Window
    installUiErrorHandlers(target)
    const event = new Event('unhandledrejection')
    Object.assign(event, { reason: new Error('request failed') })
    target.dispatchEvent(event)
    expect(sent()).toEqual([
      [
        'log_ui_error',
        { report: expect.objectContaining({ kind: 'rejection', message: 'request failed' }) },
      ],
    ])
  })

  it('never throws back into the UI when the send fails', async () => {
    vi.mocked(call).mockRejectedValueOnce(new Error('ipc down'))
    expect(() => reportUiError({ kind: 'error', message: 'x' })).not.toThrow()
    await Promise.resolve()
  })
})
