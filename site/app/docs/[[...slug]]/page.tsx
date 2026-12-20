import { source } from '@/lib/source';
import {
  DocsBody,
  DocsDescription,
  DocsPage,
  DocsTitle,
} from 'fumadocs-ui/layouts/docs/page';
import { notFound } from 'next/navigation';
import { getMDXComponents } from '@/components/mdx';
import type { Metadata } from 'next';
import { createRelativeLink } from 'fumadocs-ui/mdx';
import {
  GITHUB_URL,
  OG_IMAGE_ALT,
  OG_IMAGE_HEIGHT,
  OG_IMAGE_PATH,
  OG_IMAGE_WIDTH,
  SITE_NAME,
  absoluteUrl,
  normalizeCanonicalPath,
} from '@/lib/site';

export default async function Page(props: PageProps<'/docs/[[...slug]]'>) {
  const params = await props.params;
  const page = source.getPage(params.slug);
  if (!page) notFound();

  const { body: MDX, toc } = await page.data.load();
  const editUrl = `${GITHUB_URL}/blob/main/site/content/docs/${page.path}`;
  const canonicalPath = normalizeCanonicalPath(page.url);
  const pageUrl = absoluteUrl(page.url);

  const slugs = params.slug ?? [];
  const breadcrumbItems = [
    {
      '@type': 'ListItem',
      position: 1,
      name: SITE_NAME,
      item: absoluteUrl('/'),
    },
    {
      '@type': 'ListItem',
      position: 2,
      name: 'Docs',
      item: absoluteUrl('/docs/'),
    },
  ];
  if (slugs.length > 0 && canonicalPath !== '/docs/') {
    breadcrumbItems.push({
      '@type': 'ListItem',
      position: 3,
      name: page.data.title,
      item: pageUrl,
    });
  }

  const jsonLd = {
    '@context': 'https://schema.org',
    '@graph': [
      {
        '@type': 'BreadcrumbList',
        itemListElement: breadcrumbItems,
      },
      {
        '@type': 'TechArticle',
        headline: page.data.title,
        description: page.data.description,
        url: pageUrl,
        mainEntityOfPage: pageUrl,
        isPartOf: {
          '@type': 'WebSite',
          name: SITE_NAME,
          url: absoluteUrl('/'),
        },
        author: {
          '@type': 'Organization',
          name: SITE_NAME,
          url: GITHUB_URL,
        },
      },
    ],
  };

  return (
    <DocsPage
      toc={toc}
      full={page.data.full}
      breadcrumb={{ includeRoot: true, includePage: true }}
      tableOfContent={{
        footer: (
          <div className="toc-extra glass">
            <a href={editUrl} target="_blank" rel="noreferrer noopener">
              Edit on GitHub <span>↗</span>
            </a>
            <a
              href={`${GITHUB_URL}/issues/new/choose`}
              target="_blank"
              rel="noreferrer noopener"
            >
              Report a problem <span>↗</span>
            </a>
          </div>
        ),
      }}
    >
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(jsonLd) }}
      />
      <DocsTitle>{page.data.title}</DocsTitle>
      <DocsDescription>{page.data.description}</DocsDescription>
      <DocsBody>
        <MDX
          components={getMDXComponents({
            // this allows you to link to other pages with relative file paths
            a: createRelativeLink(source, page),
          })}
        />
      </DocsBody>
    </DocsPage>
  );
}

export async function generateStaticParams() {
  return source.generateParams();
}

export async function generateMetadata(props: PageProps<'/docs/[[...slug]]'>): Promise<Metadata> {
  const params = await props.params;
  const page = source.getPage(params.slug);
  if (!page) notFound();

  const canonical = normalizeCanonicalPath(page.url);
  const fullTitle = `${page.data.title} · ${SITE_NAME}`;

  return {
    title: page.data.title,
    description: page.data.description,
    alternates: {
      canonical,
    },
    openGraph: {
      title: fullTitle,
      description: page.data.description,
      url: canonical,
      siteName: SITE_NAME,
      locale: 'en_US',
      type: 'article',
      images: [
        {
          url: OG_IMAGE_PATH,
          width: OG_IMAGE_WIDTH,
          height: OG_IMAGE_HEIGHT,
          alt: OG_IMAGE_ALT,
        },
      ],
    },
    twitter: {
      card: 'summary_large_image',
      title: fullTitle,
      description: page.data.description,
      images: [
        {
          url: OG_IMAGE_PATH,
          alt: OG_IMAGE_ALT,
        },
      ],
    },
  };
}
