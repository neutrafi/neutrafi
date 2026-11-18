/**
 * Pairing URI from the desktop QR code.
 *
 * Grammar: `neutrafi://pair?v=1&host=…&port=…&fp=sha256:<64 hex>&token=…`
 * See docs/protocol/LOCAL_PROTOCOL.md §4.2.
 */

export interface PairIntent {
  version: 1;
  host: string;
  port: number;
  fingerprint: string;
  token: string;
  name?: string;
}

export function parsePairUri(input: string): PairIntent {
  let url: URL;
  try {
    url = new URL(input);
  } catch {
    throw new Error('That is not a pairing code.');
  }
  if (url.protocol !== 'neutrafi:' || url.hostname !== 'pair') {
    throw new Error('That QR code is not an Neutrafi pairing code.');
  }
  const params = url.searchParams;
  if (params.get('v') !== '1') throw new Error('This pairing code needs a newer app.');
  const host = params.get('host')?.trim() ?? '';
  if (!host) throw new Error('The pairing code is missing the desktop address.');
  const port = Number(params.get('port'));
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error('The pairing code has an invalid port.');
  }
  const fingerprint = params.get('fp')?.toLowerCase() ?? '';
  if (!/^sha256:[0-9a-f]{64}$/.test(fingerprint)) {
    throw new Error('The pairing code has an invalid certificate pin.');
  }
  const token = params.get('token') ?? '';
  if (!/^[A-Za-z0-9_-]{16,512}$/.test(token)) {
    throw new Error('The pairing code has an invalid token.');
  }
  const name = params.get('name')?.trim() || undefined;
  return { version: 1, host, port, fingerprint, token, name };
}
