import { browseDesktops, type FoundService } from '../native'
import { browseForDesktops, findMovedDesktop } from '../discovery'

jest.mock('../native', () => ({ browseDesktops: jest.fn() }))

const PIN = `sha256:${'9f'.repeat(32)}`
const OTHER_PIN = `sha256:${'ab'.repeat(32)}`

function service(
  overrides: Partial<FoundService> = {},
  txt: Record<string, string> = {},
): FoundService {
  return {
    name: 'Studio Mac',
    host: '192.168.1.24',
    port: 47931,
    txt: { v: '1', name: 'Studio Mac', pair: '1', fp: PIN, ...txt },
    ...overrides,
  }
}

const browse = browseDesktops as jest.MockedFunction<typeof browseDesktops>

beforeEach(() => {
  browse.mockReset()
})

describe('browseForDesktops', () => {
  test('lists a valid NFRP v1 desktop with its name and whether pairing is open', async () => {
    browse.mockResolvedValue([service()])
    const outcome = await browseForDesktops()
    expect(browse).toHaveBeenCalledWith(3_000)
    expect(outcome).toEqual({
      kind: 'found',
      desktops: [
        {
          name: 'Studio Mac',
          host: '192.168.1.24',
          port: 47931,
          fingerprint: PIN,
          pairingOpen: true,
        },
      ],
    })
  })

  test('drops services that cannot be pinned, pinned wrongly, or not local', async () => {
    browse.mockResolvedValue([
      service({}, { fp: undefined as unknown as string }),
      service({}, { fp: 'sha256:ABC' }),
      service({}, { v: '2' }),
      service({}, { proto: 'ws' }),
      service({}, { path: '/v2' }),
      service({ host: '8.8.8.8' }),
      service({ port: 0 }),
      service({}, { pair: '0' }),
    ])
    const outcome = await browseForDesktops()
    expect(outcome.kind).toBe('found')
    if (outcome.kind !== 'found') return
    expect(outcome.desktops).toHaveLength(1)
    expect(outcome.desktops[0].pairingOpen).toBe(false)
  })

  test('uses an IPv4 address that iOS reports with its network interface', async () => {
    browse.mockResolvedValue([service({ host: '192.168.1.24%en0' })])
    const outcome = await browseForDesktops()
    expect(outcome.kind === 'found' && outcome.desktops[0].host).toBe('192.168.1.24')
  })

  test('keeps the interface of a link-local IPv6 address', async () => {
    browse.mockResolvedValue([service({ host: 'fe80::1c2d%en0' })])
    const outcome = await browseForDesktops()
    expect(outcome.kind === 'found' && outcome.desktops[0].host).toBe('fe80::1c2d%en0')
  })

  test('reports none when nothing usable is found', async () => {
    browse.mockResolvedValue([])
    await expect(browseForDesktops()).resolves.toEqual({ kind: 'none' })
  })

  test('reports refused when iOS refuses Local Network access', async () => {
    browse.mockRejectedValue(Object.assign(new Error('denied'), { code: 'local_network_denied' }))
    await expect(browseForDesktops()).resolves.toEqual({ kind: 'refused' })
  })

  test('reports none when the browse fails for another reason', async () => {
    browse.mockRejectedValue(new Error('boom'))
    await expect(browseForDesktops()).resolves.toEqual({ kind: 'none' })
  })
})

describe('findMovedDesktop', () => {
  test('finds the saved desktop at a new address by its pin', async () => {
    browse.mockResolvedValue([service({ host: '192.168.1.40', port: 47932 })])
    await expect(findMovedDesktop(PIN, { host: '192.168.1.24', port: 47931 })).resolves.toEqual({
      host: '192.168.1.40',
      port: 47932,
    })
  })

  test('never picks a desktop whose pin differs, even when it is the only one', async () => {
    browse.mockResolvedValue([service({ host: '192.168.1.40' }, { fp: OTHER_PIN })])
    await expect(findMovedDesktop(PIN, { host: '192.168.1.24', port: 47931 })).resolves.toBeNull()
  })

  test('returns null when the match is still at the saved address', async () => {
    browse.mockResolvedValue([service()])
    await expect(findMovedDesktop(PIN, { host: '192.168.1.24', port: 47931 })).resolves.toBeNull()
  })

  test('returns null when Local Network is refused or nothing is found', async () => {
    browse.mockRejectedValueOnce(
      Object.assign(new Error('denied'), { code: 'local_network_denied' }),
    )
    await expect(findMovedDesktop(PIN, {})).resolves.toBeNull()
    browse.mockResolvedValueOnce([])
    await expect(findMovedDesktop(PIN, {})).resolves.toBeNull()
  })
})
