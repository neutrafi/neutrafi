import { Reconnector } from '../reconnect'

describe('Reconnector next try', () => {
  beforeEach(() => {
    jest.useFakeTimers()
  })
  afterEach(() => {
    jest.useRealTimers()
  })

  test('reports the time of the next automatic try and clears it while trying', async () => {
    const times: Array<number | null> = []
    const attempt = jest.fn(async () => 'failed' as const)
    const reconnector = new Reconnector(attempt, undefined, (at) => times.push(at))
    const now = Date.now()
    reconnector.start()
    expect(times.at(-1)).toBe(now + 1_000)
    await jest.advanceTimersByTimeAsync(1_000)
    expect(attempt).toHaveBeenCalledTimes(1)
    // After the failed try, the next wait is 2 s.
    expect(times.at(-1)).toBe(Date.now() + 2_000)
    reconnector.stop()
    expect(times.at(-1)).toBeNull()
  })

  test('a replaced try that ends late leaves the retries started after it running', async () => {
    let end!: (result: 'stopped') => void
    const attempt = jest.fn(() => new Promise<'stopped'>((resolve) => (end = resolve)))
    const reconnector = new Reconnector(attempt)
    reconnector.start()
    await jest.advanceTimersByTimeAsync(1_000)
    // Pairing another desktop stops the retries; when it fails they start again.
    reconnector.stop()
    reconnector.start()
    end('stopped')
    await jest.advanceTimersByTimeAsync(1_000)
    expect(attempt).toHaveBeenCalledTimes(2)
    reconnector.stop()
  })
})
