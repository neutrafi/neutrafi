/** Field checks for one parsed JSON message. Each throws with the field's path. */

export type JsonObject = Record<string, unknown>

class ProtocolParseError extends Error {
  constructor(
    readonly path: string,
    message: string,
  ) {
    super(`${path}: ${message}`)
    this.name = 'ProtocolParseError'
  }
}

export function fail(path: string, message: string): never {
  throw new ProtocolParseError(path, message)
}

export function record(value: unknown, path: string): JsonObject {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    fail(path, 'expected an object')
  }
  return value as JsonObject
}

/** Size of `text` in UTF-8. */
export function utf8Length(text: string): number {
  let bytes = 0
  for (const character of text) {
    const code = character.codePointAt(0) ?? 0
    bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4
  }
  return bytes
}

/** 1 to `max` characters. An emoji counts as one, as in the schema and on the desktop. */
export function text(value: unknown, path: string, max: number): string {
  if (typeof value !== 'string' || value.length === 0) fail(path, 'expected a non-empty string')
  if (value.length > max && [...value].length > max)
    fail(path, `expected at most ${max} characters`)
  return value
}

/** A message, survey, point, profile or target id. */
export function id(value: unknown, path: string, max = 64): string {
  const checked = text(value, path, max)
  if (!/^[A-Za-z0-9_.:-]+$/.test(checked)) fail(path, 'expected letters, digits, _ . : or -')
  return checked
}

/** A pairing or session token. */
export function token(value: unknown, path: string): string {
  const checked = text(value, path, 512)
  if (!/^[A-Za-z0-9_-]{16,}$/.test(checked)) fail(path, 'expected 16 to 512 base64url characters')
  return checked
}

/** 32 bytes as lowercase hex: a SHA-256 or a pairing nonce. */
export function hex32(value: unknown, path: string): string {
  const checked = text(value, path, 64)
  if (!/^[0-9a-f]{64}$/.test(checked)) fail(path, 'expected 64 lowercase hex characters')
  return checked
}

export function number(value: unknown, path: string, min: number, max: number): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) fail(path, 'expected a finite number')
  if (value < min || value > max) fail(path, `expected ${min} to ${max}`)
  return value
}

export function integer(value: unknown, path: string, min: number, max: number): number {
  const n = number(value, path, min, max)
  if (!Number.isInteger(n)) fail(path, 'expected an integer')
  return n
}

export function boolean(value: unknown, path: string): boolean {
  if (typeof value !== 'boolean') fail(path, 'expected a boolean')
  return value
}

export function list(value: unknown, path: string, min: number, max: number): unknown[] {
  if (!Array.isArray(value)) fail(path, 'expected an array')
  if (value.length < min || value.length > max) fail(path, `expected ${min} to ${max} entries`)
  return value
}

export function oneOf<T extends string>(value: unknown, path: string, allowed: readonly T[]): T {
  if (typeof value !== 'string' || !allowed.includes(value as T)) {
    fail(path, `expected one of ${allowed.join(', ')}`)
  }
  return value as T
}

/**
 * Run `check` on an optional field. The desktop reads `null` as absent, so
 * `null` is removed here and the app only ever sees a value or nothing.
 */
export function optional(
  owner: JsonObject,
  key: string,
  path: string,
  check: (value: unknown, path: string) => unknown,
): void {
  if (owner[key] === null) delete owner[key]
  if (owner[key] !== undefined) check(owner[key], `${path}.${key}`)
}
