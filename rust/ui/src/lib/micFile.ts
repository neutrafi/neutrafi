/**
 * Microphone calibration file parser.
 *
 * Vendor files are plain text: an optional header block and two columns of
 * Hz / dB, plus an optional phase column that is ignored (as in REW exports and
 * the Rust parsers), separated by whitespace, comma or semicolon. The parser is strict
 * about the things an EQ engine cannot repair (NaN, duplicate or non-monotonic
 * frequency points, fewer than two points) and reports the source line for each
 * problem so the import screen can show it.
 */

interface MicCalibrationPoint {
  hz: number
  db: number
}

export type MicOrientation = 0 | 30 | 90

type MicPolarity = 'measured' | 'ambiguous'

export interface MicCalibration {
  model: string
  serial: string | null
  orientation: MicOrientation | null
  sensitivityDb: number | null
  rangeLabel: string
  lowHz: number
  highHz: number
  pointCount: number
  points: MicCalibrationPoint[]
  headerLines: string[]
  polarity: MicPolarity
  fileName: string
  raw: string
}

/** Lowercase hex SHA-256 of a calibration file's text. */
export async function micFileSha256(text: string): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text))
  return Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, '0')).join('')
}

export interface MicParseError {
  line: number
  message: string
}

export type MicParseResult =
  { ok: true; calibration: MicCalibration } | { ok: false; errors: MicParseError[] }

const COMMENT_PREFIXES = ['#', '//', ';', '*']
const NUMBER = /[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?/

function stripComment(line: string): string {
  const hash = line.indexOf('#')
  return (hash >= 0 ? line.slice(0, hash) : line).trim()
}

/**
 * Where something else separates the columns, a comma between two digits is a
 * decimal comma: `20,5;-1,2` is 20.5 and -1.2.
 */
function splitColumns(line: string): string[] {
  const fields = line.split(/[\s;]+/).filter(Boolean)
  const decimalCommas =
    !line.includes('.') && fields.length > 1 && fields.some((field) => /\d,\d/.test(field))
  return decimalCommas
    ? fields.map((field) => field.replace(',', '.'))
    : line.split(/[\s,;]+/).filter(Boolean)
}

function formatHz(hz: number): string {
  if (hz >= 1000) {
    const kilo = hz / 1000
    return `${Number.isInteger(kilo) ? kilo.toFixed(0) : kilo.toFixed(1)} kHz`
  }
  return `${Number.isInteger(hz) ? hz.toFixed(0) : hz.toFixed(1)} Hz`
}

function parseNumber(value: string): number {
  const match = value.match(NUMBER)
  if (!match) return Number.NaN
  return Number(match[0])
}

function headerValue(headers: string[], keys: RegExp): string | null {
  for (const header of headers) {
    const match = header.match(keys)
    if (match?.[1]) return match[1].trim()
  }
  return null
}

function normaliseOrientation(value: string | null): MicOrientation | null {
  if (!value) return null
  const match = value.match(/\d+/)
  if (!match) return null
  const degrees = Number(match[0])
  return degrees === 0 || degrees === 30 || degrees === 90 ? degrees : null
}

function modelFromFileName(fileName: string): string {
  const base = fileName
    .replace(/\.[^.]+$/, '')
    .replace(/[_-]+/g, ' ')
    .trim()
  return base || 'Unnamed microphone'
}

/** Whether a line says that the values are inverted; the same rule as `nf_room::mic`. */
function isMarkedInverted(line: string): boolean {
  const words = line.toLowerCase().match(/[a-z0-9]+/g) ?? []
  return words.some(
    (word, index) =>
      (word === 'inverted' ||
        (word === 'invert' && ['polarity', 'sign'].includes(words[index + 1]))) &&
      !['not', 'non'].includes(words[index - 1]) &&
      !['no', 'false'].includes(words[index + 1]),
  )
}

function looksNumericRow(values: string[]): boolean {
  if (values.length !== 2 && values.length !== 3) return false
  return values.every((value) => NUMBER.test(value))
}

/**
 * Parse a vendor calibration file. Never throws: read errors, encoding errors
 * and malformed rows all come back as line-numbered `MicParseError`s.
 */
export function parseMicCalibration(text: string, fileName = 'calibration.txt'): MicParseResult {
  const lines = text.replace(/\r\n?/g, '\n').split('\n')
  const errors: MicParseError[] = []
  const points: MicCalibrationPoint[] = []
  const headerLines: string[] = []
  let sawData = false

  for (let index = 0; index < lines.length; index += 1) {
    const lineNumber = index + 1
    const raw = lines[index].trim()
    if (!raw) continue
    if (isMarkedInverted(raw)) {
      const message =
        "The file is marked as inverted: its values are a correction, not the microphone's response. Use the file with the measured response, or reverse the sign of every value and delete this line."
      return { ok: false, errors: [{ line: lineNumber, message }] }
    }
    if (COMMENT_PREFIXES.some((prefix) => raw.startsWith(prefix))) {
      headerLines.push(raw.replace(/^[#/*;\s]+/, '').trim())
      continue
    }
    const line = stripComment(raw)
    if (!line) continue

    const columns = splitColumns(line)
    if (!looksNumericRow(columns)) {
      // Header lines without a numeric pair are allowed; rows that start like
      // data but are malformed are not.
      const startsNumeric = NUMBER.test(columns[0] ?? '')
      if (startsNumeric) {
        errors.push({
          line: lineNumber,
          message: `Expected Hz and dB columns, with an optional phase column, found ${columns.length}.`,
        })
      } else {
        headerLines.push(line)
      }
      continue
    }

    sawData = true
    const hz = parseNumber(columns[0])
    const db = parseNumber(columns[1])
    if (!Number.isFinite(hz) || Number.isNaN(hz)) {
      errors.push({ line: lineNumber, message: 'Frequency is not a number.' })
      continue
    }
    if (!Number.isFinite(db) || Number.isNaN(db)) {
      errors.push({ line: lineNumber, message: 'Calibration value is not a number.' })
      continue
    }
    if (hz <= 0) {
      errors.push({ line: lineNumber, message: 'Frequency must be greater than 0 Hz.' })
      continue
    }
    if (points.length > 0) {
      const previous = points[points.length - 1]
      if (hz === previous.hz) {
        errors.push({ line: lineNumber, message: `Duplicate ${formatHz(hz)}.` })
        continue
      }
      if (hz < previous.hz) {
        errors.push({
          line: lineNumber,
          message: `Frequency ${formatHz(hz)} is below the previous ${formatHz(previous.hz)}; points must increase.`,
        })
        continue
      }
    }
    points.push({ hz, db })
  }

  if (!sawData) {
    errors.push({ line: 1, message: 'That file is not a frequency response (no Hz/dB pairs).' })
  }
  if (points.length < 2) {
    errors.push({ line: 1, message: 'A calibration file needs at least two points.' })
  }
  if (errors.length > 0) return { ok: false, errors }

  const header = headerLines.join('\n')
  const serial =
    headerValue(
      headerLines,
      /(?:serno|serial(?:\s*(?:no\.?|number|#))?)\s*[:=#]?\s*([A-Za-z0-9._-]+)/i,
    ) ?? null
  const orientation = normaliseOrientation(
    headerValue(headerLines, /(\d{1,3})\s*(?:°|deg(?:rees)?)/i),
  )
  // miniDSP's `Sens Factor` is not a level at 94 dB SPL, so it is not read as one.
  const sensitivityMatch = header.match(
    /(?:sensitivity|sens(?:itivity)?)\s*[:=]?\s*(-?\d+(?:\.\d+)?)\s*(?:db|dbfs)/i,
  )
  const sensitivityDb = sensitivityMatch ? Number(sensitivityMatch[1]) : null
  const model =
    headerValue(headerLines, /model\s*[:=]\s*([^\n,;]+)/i) ??
    (serial
      ? (headerValue(headerLines, /^([^,\n]+?)\s+serial\b/i) ?? modelFromFileName(fileName))
      : modelFromFileName(fileName))
  const polarity: MicPolarity = /as measured|measured response|calibration/i.test(header)
    ? 'measured'
    : 'ambiguous'

  const lowHz = points[0].hz
  const highHz = points[points.length - 1].hz

  return {
    ok: true,
    calibration: {
      model,
      serial,
      orientation,
      sensitivityDb,
      rangeLabel: `${formatHz(lowHz)} – ${formatHz(highHz)}`,
      lowHz,
      highHz,
      pointCount: points.length,
      points,
      headerLines,
      polarity,
      fileName,
      raw: text,
    },
  }
}

/** Read a user-selected file as text; the browser only exposes text here. */
export async function readTextFile(file: File): Promise<string> {
  if (typeof file.text === 'function') return file.text()
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result ?? ''))
    reader.onerror = () => reject(reader.error ?? new Error('Could not read that file.'))
    reader.readAsText(file)
  })
}
