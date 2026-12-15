import { readFileSync } from 'node:fs';
import { join } from 'node:path';

export type ChangelogKind = 'ADDED' | 'CHANGED' | 'FIXED';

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
 * Reads the Unreleased section from ../CHANGELOG.md at build time.
 * Throws when the section or one of the three headings is missing.
 */
export function getUnreleased(): Record<Section, string[]> {
  const changelogPath = join(process.cwd(), '..', 'CHANGELOG.md');
  const source = readFileSync(changelogPath, 'utf8');
  const lines = source.split(/\r?\n/);

  const start = lines.findIndex((line) => /^##\s+\[Unreleased\]/.test(line));
  if (start === -1) {
    throw new Error('CHANGELOG.md: missing "## [Unreleased]" section');
  }

  let end = lines.length;
  for (let i = start + 1; i < lines.length; i++) {
    if (/^##\s+/.test(lines[i])) {
      end = i;
      break;
    }
  }
  const sectionLines = lines.slice(start + 1, end);

  const sections: Record<Section, string[]> = { Added: [], Changed: [], Fixed: [] };
  let current: Section | null = null;
  let seen: Record<Section, boolean> = { Added: false, Changed: false, Fixed: false };

  for (const line of sectionLines) {
    const heading = line.match(/^###\s+(Added|Changed|Fixed)\s*$/);
    if (heading) {
      current = heading[1] as Section;
      seen[current] = true;
      continue;
    }
    if (/^###\s+/.test(line)) {
      current = null;
      continue;
    }
    if (current && /^-\s+/.test(line)) {
      sections[current].push(line.replace(/^-\s+/, ''));
    }
  }

  for (const name of ['Added', 'Changed', 'Fixed'] as const) {
    if (!seen[name]) {
      throw new Error(`CHANGELOG.md: missing "### ${name}" heading in Unreleased`);
    }
  }

  return sections;
}

export function getChangelogEntries(): ChangelogEntry[] {
  const sections = getUnreleased();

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
