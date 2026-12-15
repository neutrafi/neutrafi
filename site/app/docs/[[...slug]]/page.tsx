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

const GITHUB_BASE = 'https://github.com/neutrafi/neutrafi';

export default async function Page(props: PageProps<'/docs/[[...slug]]'>) {
  const params = await props.params;
  const page = source.getPage(params.slug);
  if (!page) notFound();

  const { body: MDX, toc } = await page.data.load();
  const editUrl = `${GITHUB_BASE}/blob/main/site/content/docs/${page.path}`;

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
              href={`${GITHUB_BASE}/issues/new/choose`}
              target="_blank"
              rel="noreferrer noopener"
            >
              Report a problem <span>↗</span>
            </a>
          </div>
        ),
      }}
    >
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

  return {
    title: page.data.title,
    description: page.data.description,
  };
}
