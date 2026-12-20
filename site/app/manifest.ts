import type { MetadataRoute } from 'next';
import { SITE_NAME } from '@/lib/site';

export const dynamic = 'force-static';

export default function manifest(): MetadataRoute.Manifest {
  return {
    name: `${SITE_NAME} — System-wide EQ with room and headphone correction`,
    short_name: SITE_NAME,
    description:
      'Open-source, system-wide equalizer with room and headphone correction for macOS Core Audio, plus CLAP/VST3/AU plugin and phone companion.',
    start_url: '/',
    display: 'standalone',
    background_color: '#000000',
    theme_color: '#000000',
    icons: [
      {
        src: '/icon-192.png',
        sizes: '192x192',
        type: 'image/png',
      },
      {
        src: '/icon-512.png',
        sizes: '512x512',
        type: 'image/png',
      },
      {
        src: '/favicon.svg',
        sizes: 'any',
        type: 'image/svg+xml',
      },
    ],
  };
}
