import { assertLocalHost, isLocalHost, parsePairUri } from '../pairing'

const FP = 'sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08'
const TOKEN = '2sF9qZ7mK4pR8vT1xW6yB3nJ5hL0cD9aE2gU4iS7oQ'

const uriFor = (host: string) =>
  `neutrafi://pair?v=1&host=${encodeURIComponent(host)}&port=47931&fp=${encodeURIComponent(FP)}&token=${TOKEN}`

describe('pairing URI', () => {
  test('parses a QR payload', () => {
    const intent = parsePairUri(
      `neutrafi://pair?v=1&host=192.168.1.24&port=47931&fp=${encodeURIComponent(FP)}&token=${TOKEN}&name=Studio%20Mac`,
    )
    expect(intent).toEqual({
      version: 1,
      host: '192.168.1.24',
      port: 47931,
      fingerprint: FP,
      token: TOKEN,
      name: 'Studio Mac',
    })
  })

  test('rejects another app scheme, version, port or pin', () => {
    expect(() => parsePairUri('https://pair?v=1&host=x')).toThrow(/not an Neutrafi/)
    expect(() =>
      parsePairUri(`neutrafi://pair?v=2&host=x&port=1&fp=${encodeURIComponent(FP)}&token=${TOKEN}`),
    ).toThrow(/newer app/)
    expect(() =>
      parsePairUri(
        `neutrafi://pair?v=1&host=x&port=99999&fp=${encodeURIComponent(FP)}&token=${TOKEN}`,
      ),
    ).toThrow(/invalid port/)
    expect(() =>
      parsePairUri(`neutrafi://pair?v=1&host=x&port=1&fp=sha256:abc&token=${TOKEN}`),
    ).toThrow(/certificate pin/)
    expect(() =>
      parsePairUri(
        'neutrafi://pair?v=1&host=x&port=1&fp=sha256%3A9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08&token=short',
      ),
    ).toThrow(/invalid token/)
  })

  test('accepts every local address range and its edges', () => {
    const accepted = [
      'studio.local',
      'Studio.LOCAL',
      'studio.local.',
      'localhost',
      '127.0.0.1',
      '127.255.255.255',
      '10.0.0.0',
      '10.0.0.1',
      '10.255.255.255',
      '172.16.0.0',
      '172.31.255.255',
      '192.168.0.0',
      '192.168.255.255',
      '169.254.0.0',
      '169.254.255.255',
      '100.64.0.0',
      '100.127.255.255',
      '::1',
      '0:0:0:0:0:0:0:1',
      'fe80::',
      'fe80::1',
      'febf:ffff::1',
      'fc00::',
      'fdff:ffff::1',
      '[fe80::1]',
      ' 192.168.1.24 ',
    ]
    for (const host of accepted) {
      expect(isLocalHost(host)).toBe(true)
      const intent = parsePairUri(uriFor(host))
      expect(intent.host).toBe(host.trim())
    }
  })

  test('rejects outside ranges, lookalikes and tricky forms', () => {
    const rejected = [
      '8.8.8.8',
      '9.255.255.255',
      '11.0.0.0',
      '172.15.255.255',
      '172.32.0.0',
      '192.167.255.255',
      '192.169.0.0',
      '169.253.255.255',
      '169.255.0.0',
      '100.63.255.255',
      '100.128.0.0',
      '126.255.255.255',
      '128.0.0.1',
      '0.0.0.0',
      '224.0.0.1',
      '010.0.0.1',
      '10.0.0.01',
      '10.0.0.1.',
      '10.0.0.1.example.com',
      '10.0.0.1.evil',
      'foo.local.evil.com',
      'evil.localhost',
      'local',
      'fe7f::1',
      'fec0::1',
      'fbff::1',
      'fe00::1',
      '2001:db8::1',
      '::',
      '::ffff:192.168.1.1',
      '::ffff:127.0.0.1',
      '::ffff:7f00:1',
      '::ffff:c0a8:0101',
      '1::2::3',
      'ge80::1',
    ]
    for (const host of rejected) {
      expect(isLocalHost(host)).toBe(false)
      expect(() => parsePairUri(uriFor(host))).toThrow(/local network/)
    }
    expect(() => assertLocalHost('8.8.8.8')).toThrow(/local network/)
  })
})
