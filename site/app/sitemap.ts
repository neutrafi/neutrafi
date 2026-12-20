import type { MetadataRoute } from 'next';
import { source } from '@/lib/source';
import { absoluteUrl } from '@/lib/site';

export const dynamic = 'force-static';

export default function sitemap(): MetadataRoute.Sitemap {
  const seen = new Set<string>();
  const entries: MetadataRoute.Sitemap = [];

  const add = (path: string, priority: number) => {
    const url = absoluteUrl(path);
    if (seen.has(url)) return;
    seen.add(url);
    entries.push({
      url,
      changeFrequency: 'weekly',
      priority,
    });
  };

  add('/', 1.0);
  add('/docs/', 0.9);

  for (const page of source.getPages()) {
    add(page.url, page.url === '/docs' ? 0.9 : 0.7);
  }

  return entries;
}
