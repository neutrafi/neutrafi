import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

/**
 * Type-size guard (UX audit F-12): no rendered text below 10 px. Greps src for
 * Tailwind arbitrary sizes, inline fontSize and CSS font-size under the floor.
 */
const SRC = join(__dirname, '..')
const FLOOR = 10

function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) return sourceFiles(path)
    return /\.(tsx?|css)$/.test(name) && !name.endsWith('typeFloor.test.ts') ? [path] : []
  })
}

const PATTERNS: RegExp[] = [
  /text-\[(\d+(?:\.\d+)?)px\]/g,
  /fontSize\s*[:=]\s*\{?\s*['"]?(\d+(?:\.\d+)?)/g,
  /(?<![-\w])font-size:\s*(\d+(?:\.\d+)?)px/g,
]

describe('type floor', () => {
  it(`never renders text below ${FLOOR}px`, () => {
    const offenders: string[] = []
    for (const file of sourceFiles(SRC)) {
      const text = readFileSync(file, 'utf8')
      for (const pattern of PATTERNS) {
        for (const match of text.matchAll(pattern)) {
          if (Number(match[1]) < FLOOR) offenders.push(`${file.replace(SRC, 'src')}: ${match[0]}`)
        }
      }
    }
    expect(offenders).toEqual([])
  })
})
