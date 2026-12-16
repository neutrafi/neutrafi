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

/** Plain sentence used for an endpoint outside the local network. */
export const LOCAL_HOST_ERROR =
  'That desktop address is not on your local network. Use a local address such as 192.168.1.24 or a name ending in .local.';

function parseStrictIpv4(host: string): number[] | null {
  const parts = host.split('.');
  if (parts.length !== 4) return null;
  const octets: number[] = [];
  for (const part of parts) {
    // Reject leading zeros and non-decimal forms such as 010, 0x0a or 10.
    if (!/^(0|[1-9][0-9]{0,2})$/.test(part)) return null;
    const value = Number(part);
    if (value > 255) return null;
    octets.push(value);
  }
  return octets;
}

function isLocalIpv4([a, b]: number[]): boolean {
  if (a === 10 || a === 127) return true; // RFC 1918 10/8, loopback 127/8
  if (a === 172 && b >= 16 && b <= 31) return true; // RFC 1918 172.16/12
  if (a === 192 && b === 168) return true; // RFC 1918 192.168/16
  if (a === 169 && b === 254) return true; // link-local 169.254/16
  if (a === 100 && b >= 64 && b <= 127) return true; // CGNAT 100.64/10 (Tailscale, VPNs)
  return false;
}

function parseIpv6(host: string): number[] | null {
  if (!host || host.includes('.') || !/^[0-9a-f:]+$/.test(host)) return null;
  const double = host.indexOf('::');
  let groups: string[];
  if (double !== -1) {
    if (host.indexOf('::', double + 2) !== -1) return null;
    const left = host.slice(0, double);
    const right = host.slice(double + 2);
    const head = left ? left.split(':') : [];
    const tail = right ? right.split(':') : [];
    if (head.some((part) => part === '') || tail.some((part) => part === '')) return null;
    const missing = 8 - (head.length + tail.length);
    if (missing < 1) return null;
    groups = [...head, ...Array<string>(missing).fill('0'), ...tail];
  } else {
    groups = host.split(':');
    if (groups.length !== 8) return null;
  }
  const bytes: number[] = [];
  for (const group of groups) {
    if (!/^[0-9a-f]{1,4}$/.test(group)) return null;
    const value = Number.parseInt(group, 16);
    bytes.push(value >> 8, value & 0xff);
  }
  return bytes;
}

function isLocalIpv6(bytes: number[]): boolean {
  if (bytes.length !== 16) return false;
  // ::1
  if (bytes.slice(0, 15).every((byte) => byte === 0) && bytes[15] === 1) return true;
  // fe80::/10
  if (bytes[0] === 0xfe && (bytes[1] & 0xc0) === 0x80) return true;
  // fc00::/7
  if ((bytes[0] & 0xfe) === 0xfc) return true;
  return false;
}

function isLocalName(host: string): boolean {
  const name = host.endsWith('.') ? host.slice(0, -1) : host;
  if (name === 'localhost') return true;
  if (!name.endsWith('.local') || name.length <= '.local'.length) return false;
  return name
    .split('.')
    .every((label) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(label));
}

/** Whether `host` is an accepted local-network address or `.local` name. */
export function isLocalHost(input: string): boolean {
  let host = input.trim().toLowerCase();
  if (!host) return false;
  const bracketed = /^\[(.*)\]$/.exec(host);
  if (bracketed) host = bracketed[1];
  if (!host) return false;
  if (host.includes(':')) {
    let address = host;
    const zone = address.indexOf('%');
    if (zone !== -1) {
      if (zone === address.length - 1) return false;
      address = address.slice(0, zone);
    }
    const bytes = parseIpv6(address);
    return bytes !== null && isLocalIpv6(bytes);
  }
  if (/^[0-9.]+$/.test(host)) {
    const octets = parseStrictIpv4(host);
    return octets !== null && isLocalIpv4(octets);
  }
  return isLocalName(host);
}

/** Throw the plain local-network sentence unless `host` is local. */
export function assertLocalHost(host: string): void {
  if (!isLocalHost(host)) throw new Error(LOCAL_HOST_ERROR);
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
  assertLocalHost(host);
  const name = params.get('name')?.trim() || undefined;
  return { version: 1, host, port, fingerprint, token, name };
}
