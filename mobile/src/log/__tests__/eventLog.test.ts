import {
  capLog,
  clearSecrets,
  createEventLog,
  formatLine,
  LOG_FILE_NAME,
  MAX_LOG_BYTES,
  pruneLog,
  redact,
  registerSecret,
  RETENTION_MS,
  SEND_LOG_BYTES,
  type LogStore,
} from '../eventLog'

const DAY = 24 * 60 * 60 * 1000
const NOW = Date.parse('2026-12-19T12:00:00.000Z')

function memoryStore(initial = ''): LogStore & { text: string } {
  const store = {
    text: initial,
    async read() {
      return store.text
    },
    async write(text: string) {
      store.text = text
    },
  }
  return store
}

function line(at: number, event: string, detail = ''): string {
  return `${new Date(at).toISOString()} info ${event}${detail ? ` ${detail}` : ''}\n`
}

describe('redact', () => {
  beforeEach(() => clearSecrets())

  test('replaces IPv4 addresses with an optional port and keeps version numbers', () => {
    expect(redact('connect 192.168.1.20:47931 failed')).toBe('connect <ip> failed')
    expect(redact('desktop 10.0.0.5 and 8.8.8.8')).toBe('desktop <ip> and <ip>')
    expect(redact('app 0.1.0 on 2026')).toBe('app 0.1.0 on 2026')
  })

  test('replaces IPv6 addresses and keeps clock times', () => {
    expect(redact('peer fe80::1 up')).toBe('peer <ip> up')
    expect(redact('peer 2001:db8:85a3:0:0:8a2e:370:7334 up')).toBe('peer <ip> up')
    expect(redact('at 10:00:00 and 2026-12-19T10:00:00.000Z')).toBe(
      'at 10:00:00 and 2026-12-19T10:00:00.000Z',
    )
  })

  test('removes pairing codes and keyed token values', () => {
    expect(redact('code 482913 rejected')).toBe('code <redacted> rejected')
    expect(redact('token=abc123DEF')).toBe('token=<redacted>')
    expect(redact('{"sessionToken": "xyz"}')).toBe('{"sessionToken": "<redacted>"}')
    expect(redact('pin: 1234')).toBe('pin: <redacted>')
  })

  test('removes long tokens that mix letters and digits, but keeps plain words', () => {
    expect(redact('fp 0123456789abcdef0123456789abcdef0123456789abcdef')).toBe('fp <token>')
    expect(redact('a plainlettersonlywordthatislong here')).toBe(
      'a plainlettersonlywordthatislong here',
    )
  })

  test('removes exact values registered from secure storage', () => {
    registerSecret('s3cret-session-value')
    registerSecret('abc')
    expect(redact('left s3cret-session-value here abc')).toBe('left <redacted> here abc')
  })
})

describe('formatLine', () => {
  test('writes one redacted line: time, level, event, detail', () => {
    const at = new Date('2026-12-19T10:00:00.000Z')
    expect(formatLine(at, 'warn', 'connection.dropped', 'peer 192.168.1.9\nretry')).toBe(
      '2026-12-19T10:00:00.000Z warn connection.dropped peer <ip> retry',
    )
    expect(formatLine(at, 'info', 'pair.started')).toBe(
      '2026-12-19T10:00:00.000Z info pair.started',
    )
  })

  test('keeps the event name to short safe characters', () => {
    const at = new Date('2026-12-19T10:00:00.000Z')
    expect(formatLine(at, 'error', 'bad name\u0000!')).toBe(
      '2026-12-19T10:00:00.000Z error bad_name__',
    )
  })
})

describe('pruneLog', () => {
  test('drops lines older than seven days and keeps newer ones', () => {
    const text = line(NOW - RETENTION_MS - DAY, 'old') + line(NOW - DAY, 'new')
    expect(pruneLog(text, NOW)).toBe(line(NOW - DAY, 'new'))
  })

  test('keeps a line exactly seven days old', () => {
    const text = line(NOW - RETENTION_MS, 'edge')
    expect(pruneLog(text, NOW)).toBe(text)
  })

  test('keeps lines whose time it cannot read', () => {
    expect(pruneLog('not a log line\n', NOW)).toBe('not a log line\n')
  })
})

describe('capLog', () => {
  test('returns the text unchanged when it fits', () => {
    const text = line(NOW, 'a') + line(NOW, 'b')
    expect(capLog(text, 1024)).toBe(text)
  })

  test('drops the oldest lines first and never splits a line', () => {
    const first = line(NOW, 'first-event')
    const second = line(NOW, 'second-event')
    const third = line(NOW, 'third-event')
    const capped = capLog(first + second + third, second.length + third.length)
    expect(capped).toBe(second + third)
  })

  test('the default cap is one megabyte', () => {
    expect(MAX_LOG_BYTES).toBe(1024 * 1024)
    const big = `${'x'.repeat(MAX_LOG_BYTES)}\n`
    expect(capLog(big + line(NOW, 'last'))).toBe(line(NOW, 'last'))
  })
})

describe('createEventLog', () => {
  test('appends redacted lines and reads them back', async () => {
    const store = memoryStore()
    const log = createEventLog(store, () => NOW)
    await log.log('info', 'pair.started', 'method=code')
    await log.log('error', 'request.failed', 'host 10.1.2.3 refused')
    const text = await log.read()
    expect(text).toBe(
      `${new Date(NOW).toISOString()} info pair.started method=code\n` +
        `${new Date(NOW).toISOString()} error request.failed host <ip> refused\n`,
    )
  })

  test('prunes old lines when it starts and when it appends', async () => {
    const store = memoryStore(line(NOW - 8 * DAY, 'ancient'))
    const log = createEventLog(store, () => NOW)
    await log.start()
    expect(store.text).toBe('')
    store.text = line(NOW - 8 * DAY, 'ancient') + line(NOW - DAY, 'kept')
    await log.log('info', 'connection.opened')
    expect(store.text).not.toContain('ancient')
    expect(store.text).toContain('kept')
  })

  test('caps the file size on every append', async () => {
    const store = memoryStore()
    const log = createEventLog(store, () => NOW)
    const filler = 'y'.repeat(900)
    store.text = `${Array.from({ length: 1200 }, () => line(NOW, 'fill', filler)).join('')}`
    await log.log('info', 'survey.capture.finished', 'point=p-9')
    expect(new TextEncoder().encode(store.text).length).toBeLessThanOrEqual(MAX_LOG_BYTES)
    expect(store.text.endsWith('survey.capture.finished point=p-9\n')).toBe(true)
  })

  test('tailForSend returns only the newest bytes, within the send limit', async () => {
    const store = memoryStore()
    const log = createEventLog(store, () => NOW)
    const body = 'z'.repeat(1000)
    store.text = Array.from({ length: 200 }, () => line(NOW, 'bulk', body)).join('')
    const tail = await log.tailForSend()
    expect(tail.length).toBeLessThanOrEqual(SEND_LOG_BYTES)
    expect(tail.endsWith(store.text.slice(-line(NOW, 'bulk', body).length))).toBe(true)
  })

  test('never throws when the store fails', async () => {
    const broken: LogStore = {
      read: async () => {
        throw new Error('disk gone')
      },
      write: async () => {
        throw new Error('disk gone')
      },
    }
    const log = createEventLog(broken, () => NOW)
    await expect(log.log('error', 'x')).resolves.toBeUndefined()
    await expect(log.start()).resolves.toBeUndefined()
  })

  test('the file name is fixed', () => {
    expect(LOG_FILE_NAME).toBe('neutrafi-phone.log')
  })
})
