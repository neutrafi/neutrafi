/**
 * The phone's own event log: one redacted line per app event, kept on this
 * phone for seven days. It never holds audio, pairing codes, tokens, keys or
 * IP addresses. Nothing leaves the phone until the user shares or sends it.
 *
 * Line format: `2026-12-19T10:00:00.000Z info pair.started detail…`
 */
import { File, Paths } from 'expo-file-system'

export type LogLevel = 'info' | 'warn' | 'error'

export const LOG_FILE_NAME = 'neutrafi-phone.log'
export const RETENTION_MS = 7 * 24 * 60 * 60 * 1000
/** The file never grows past this; the oldest lines go first. */
export const MAX_LOG_BYTES = 1024 * 1024
/** The newest this many bytes go to the desktop; well under the 128 KiB protocol limit. */
export const SEND_LOG_BYTES = 64 * 1024

/** Where the log text lives. The default keeps it in the app documents folder. */
export interface LogStore {
  read(): Promise<string>
  write(text: string): Promise<void>
}

/** Values from secure storage. Any exact occurrence is replaced before writing. */
const secrets = new Set<string>()
const MIN_SECRET_LENGTH = 6

/** Remember a value that must never reach the log (token, session, pin). */
export function registerSecret(value: string | null | undefined): void {
  if (value && value.length >= MIN_SECRET_LENGTH) secrets.add(value)
}

/** Test-only: forget every registered value. */
export function clearSecrets(): void {
  secrets.clear()
}

const IPV4 = /\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)(?::\d{1,5})?\b/g
// Runs of hex digits and colons. Only a run that is a real IPv6 address is
// replaced: eight groups, or a `::` compression. Clock times like 10:00:00 stay.
const IPV6_RUN = /[0-9A-Fa-f:]*:[0-9A-Fa-f:]*/g
const KEYED_VALUE =
  /\b((?:code|pin|token|secret|password|passphrase|key|authorization|session)[\w-]*["']?\s*[:=]\s*["']?)[^\s"',;}]+/gi
const KEYED_WORD = /\b(code|pin|token|secret|password|passphrase)(\s+)(?=\S*\d)\S+/gi
const LONG_TOKEN = /[A-Za-z0-9_-]{24,}/g

function isIPv6(run: string): boolean {
  if (!run.includes(':') || run.split(':').length - 1 < 2) return false
  return run.includes('::') || run.split(':').length === 8
}

/** Remove IP addresses, pairing codes, tokens and registered secrets. */
export function redact(text: string): string {
  let out = text.replace(IPV4, '<ip>')
  out = out.replace(IPV6_RUN, (run) => (isIPv6(run) ? '<ip>' : run))
  out = out.replace(KEYED_VALUE, '$1<redacted>')
  out = out.replace(KEYED_WORD, '$1$2<redacted>')
  out = out.replace(LONG_TOKEN, (token) => (/\d/.test(token) ? '<token>' : token))
  for (const secret of secrets) out = out.split(secret).join('<redacted>')
  return out
}

/** One log line, redacted and kept on one line. */
export function formatLine(at: Date, level: LogLevel, event: string, detail = ''): string {
  const name = event.replace(/[^a-z0-9_.]/gi, '_').slice(0, 48)
  const text = redact(detail)
    .replace(/[\r\n]+/g, ' ')
    .trim()
    .slice(0, 240)
  return `${at.toISOString()} ${level} ${name}${text ? ` ${text}` : ''}`
}

function utf8Length(text: string): number {
  let bytes = 0
  for (const character of text) {
    const code = character.codePointAt(0) ?? 0
    bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4
  }
  return bytes
}

function lineTime(line: string): number {
  return Date.parse(line.slice(0, 24))
}

/** Drop lines older than seven days. Lines without a time are kept. */
export function pruneLog(text: string, now: number): string {
  const lines = text.split('\n').filter((line) => {
    if (line === '') return false
    const at = lineTime(line)
    return Number.isNaN(at) || now - at <= RETENTION_MS
  })
  return lines.length ? `${lines.join('\n')}\n` : ''
}

/** Keep the newest lines whose total stays within `maxBytes`. */
export function capLog(text: string, maxBytes: number = MAX_LOG_BYTES): string {
  if (utf8Length(text) <= maxBytes) return text
  const lines = text.split('\n').filter((line) => line !== '')
  let total = 0
  let keep = 0
  for (let index = lines.length - 1; index >= 0; index -= 1) {
    const size = utf8Length(lines[index]) + 1
    if (total + size > maxBytes) break
    total += size
    keep += 1
  }
  return keep ? `${lines.slice(lines.length - keep).join('\n')}\n` : ''
}

export interface EventLog {
  /** Prune old lines. Call once when the app starts. */
  start(): Promise<void>
  /** Append one event. Never throws: logging must not break the app. */
  log(level: LogLevel, event: string, detail?: string): Promise<void>
  /** The whole log text, oldest first. */
  read(): Promise<string>
  /** The newest bytes that fit in one `phone_log` message. */
  tailForSend(): Promise<string>
}

export function createEventLog(store: LogStore, now: () => number = Date.now): EventLog {
  let queue: Promise<unknown> = Promise.resolve()
  const serial = <T>(task: () => Promise<T>): Promise<T> => {
    const next = queue.then(task, task)
    queue = next.catch(() => undefined)
    return next
  }
  const rewrite = async (transform: (text: string) => string) => {
    const current = await store.read()
    const next = transform(current)
    if (next !== current) await store.write(next)
    return next
  }
  return {
    start: () =>
      serial(async () => {
        await rewrite((text) => pruneLog(text, now()))
      }).catch(() => undefined),
    log: (level, event, detail) =>
      serial(async () => {
        const line = formatLine(new Date(now()), level, event, detail)
        await rewrite((text) => capLog(pruneLog(`${text}${line}\n`, now())))
      }).catch(() => undefined),
    read: () => serial(() => store.read()),
    tailForSend: () => serial(async () => capLog(await store.read(), SEND_LOG_BYTES)),
  }
}

/** The app-documents file. Created on first write. */
function documentsStore(): LogStore {
  const file = () => new File(Paths.document, LOG_FILE_NAME)
  return {
    async read() {
      const target = file()
      return target.exists ? target.text() : ''
    },
    async write(text) {
      const target = file()
      if (!target.exists) target.create()
      await target.write(text)
    },
  }
}

/** The app's log. Screens and transport code call these. */
let shared: EventLog | null = null
function eventLog(): EventLog {
  shared ??= createEventLog(documentsStore())
  return shared
}

export const startEventLog = () => eventLog().start()
export const logEvent = (level: LogLevel, event: string, detail?: string) =>
  eventLog().log(level, event, detail)
export const readEventLog = () => eventLog().read()
export const eventLogTailForSend = () => eventLog().tailForSend()

/** Log a caught error under `event`, with its message only. */
export function logError(event: string, error: unknown): Promise<void> {
  const message = error instanceof Error ? error.message : String(error)
  // The code stays in the log even when the person sees a plain sentence.
  const code = (error as { code?: unknown } | null)?.code
  return logEvent('error', event, typeof code === 'string' ? `${code}: ${message}` : message)
}
