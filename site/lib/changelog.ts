import { readFileSync } from 'node:fs';
import { join } from 'node:path';

type ChangelogKind = 'ADDED' | 'CHANGED' | 'FIXED';

export type ChangelogEntry = {
  kind: ChangelogKind;
  text: string;
};

type Section = 'Added' | 'Changed' | 'Fixed';

function stripMarkdown(text: string): string {
  return text
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/`([^`]+)`/g, '$1')
    .replace(/(\*\*|__)(.*?)\1/g, '$2')
    .replace(/(\*|_)(.*?)\1/g, '$2')
    .replace(/~~(.*?)~~/g, '$1')
    .replace(/\s+/g, ' ')
    .trim();
}

function firstSentence(text: string): string {
  const match = text.match(/^(.+?[.!?])(?:\s|$)/);
  return (match ? match[1] : text).trim();
}

/**
 * Reads the newest section with entries from ../CHANGELOG.md at build time:
 * Unreleased, or the last version just after a release. Throws when none has any.
 */
function getNewest(): Record<Section, string[]> {
  const source = readFileSync(join(process.cwd(), '..', 'CHANGELOG.md'), 'utf8');

  for (const version of source.split(/^##\s+/m).slice(1)) {
    const sections: Record<Section, string[]> = { Added: [], Changed: [], Fixed: [] };
    let current: Section | null = null;

    for (const line of version.split(/\r?\n/)) {
      const heading = line.match(/^###\s+(.*?)\s*$/);
      if (heading) {
        current = heading[1] in sections ? (heading[1] as Section) : null;
      } else if (current && /^-\s+/.test(line)) {
        sections[current].push(line.replace(/^-\s+/, ''));
      }
    }
    if (Object.values(sections).some((entries) => entries.length > 0)) return sections;
  }
  throw new Error('CHANGELOG.md: no section has an entry under Added, Changed or Fixed');
}

export function getChangelogEntries(): ChangelogEntry[] {
  const sections = getNewest();

  const pick = (section: Section, kind: ChangelogKind, limit: number): ChangelogEntry[] =>
    sections[section]
      .map((item) => firstSentence(stripMarkdown(item)))
      .filter((sentence) => !/\bsurvey\b/i.test(sentence))
      .slice(0, limit)
      .map((text) => ({ kind, text }));

  return [
    ...pick('Added', 'ADDED', 3),
    ...pick('Changed', 'CHANGED', 2),
    ...pick('Fixed', 'FIXED', 1),
  ];
}

export const CHANGELOG_URL =
  'https://github.com/neutrafi/neutrafi/blob/main/CHANGELOG.md';
