import { parsePairUri } from '../pairing';

const FP = 'sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08';
const TOKEN = '2sF9qZ7mK4pR8vT1xW6yB3nJ5hL0cD9aE2gU4iS7oQ';

describe('pairing URI', () => {
  test('parses a QR payload', () => {
    const intent = parsePairUri(
      `neutrafi://pair?v=1&host=192.168.1.24&port=47931&fp=${encodeURIComponent(FP)}&token=${TOKEN}&name=Studio%20Mac`,
    );
    expect(intent).toEqual({
      version: 1,
      host: '192.168.1.24',
      port: 47931,
      fingerprint: FP,
      token: TOKEN,
      name: 'Studio Mac',
    });
  });

  test('rejects another app scheme, version, port or pin', () => {
    expect(() => parsePairUri('https://pair?v=1&host=x')).toThrow(/not an Neutrafi/);
    expect(() => parsePairUri(`neutrafi://pair?v=2&host=x&port=1&fp=${encodeURIComponent(FP)}&token=${TOKEN}`)).toThrow(
      /newer app/,
    );
    expect(() => parsePairUri(`neutrafi://pair?v=1&host=x&port=99999&fp=${encodeURIComponent(FP)}&token=${TOKEN}`)).toThrow(
      /invalid port/,
    );
    expect(() => parsePairUri(`neutrafi://pair?v=1&host=x&port=1&fp=sha256:abc&token=${TOKEN}`)).toThrow(
      /certificate pin/,
    );
    expect(() => parsePairUri('neutrafi://pair?v=1&host=x&port=1&fp=sha256%3A9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08&token=short')).toThrow(
      /invalid token/,
    );
  });
});
