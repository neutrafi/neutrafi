export const SITE_NAME = 'Neutrafi';
const DEFAULT_PRODUCTION_SITE_URL = 'https://neutrafi.com';
export const GITHUB_URL = 'https://github.com/neutrafi/neutrafi';
export const SPONSORS_URL = 'https://github.com/sponsors/Kallz02';
export const OG_IMAGE_PATH = '/og-image.png';
export const OG_IMAGE_ALT =
  'Neutrafi — open-source, system-wide EQ with room and headphone correction for macOS, Windows and Linux';
export const OG_IMAGE_WIDTH = 1200;
export const OG_IMAGE_HEIGHT = 630;

function resolveSiteUrl(): string {
  const configured = process.env.NEXT_PUBLIC_SITE_URL?.trim();
  const isProd = process.env.NODE_ENV === 'production';

  if (configured) {
    const parsed = new URL(configured);
    if (isProd && (parsed.hostname === 'localhost' || parsed.hostname === '127.0.0.1')) {
      throw new Error(
        `NEXT_PUBLIC_SITE_URL must not point to ${parsed.hostname} in production builds.`,
      );
    }
    return parsed.origin;
  }

  return isProd ? DEFAULT_PRODUCTION_SITE_URL : 'http://localhost:3000';
}

export const SITE_URL = resolveSiteUrl();

/** Normalize a route path to match Next.js `trailingSlash: true`. */
export function normalizeCanonicalPath(path: string): string {
  const withLeading = path.startsWith('/') ? path : `/${path}`;
  return withLeading.endsWith('/') ? withLeading : `${withLeading}/`;
}

export function absoluteUrl(path: string): string {
  return `${SITE_URL}${normalizeCanonicalPath(path)}`;
}
