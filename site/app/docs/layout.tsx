import { RootProvider } from 'fumadocs-ui/provider/next';
import { source } from '@/lib/source';
import { DocsLayout } from 'fumadocs-ui/layouts/docs';
import { baseOptions } from '@/lib/layout.shared';
import { DocsTabs } from '@/components/docs/docs-tabs';
import StaticSearchDialog from '@/components/docs/search-dialog';
import { SPONSORS_URL } from '@/lib/site';

const layoutStyle = {
  gridTemplate: '"sidebar main toc" 1fr / 288px minmax(0, 1fr) 232px',
  alignItems: 'start',
} as React.CSSProperties;

export default function Layout({ children }: LayoutProps<'/docs'>) {
  return (
    <RootProvider
      search={{ SearchDialog: StaticSearchDialog }}
      theme={{ attribute: 'class', defaultTheme: 'system' }}
    >
      <DocsLayout
        tree={source.getPageTree()}
        {...baseOptions()}
        tabs={false}
        sidebar={{
          collapsible: false,
          banner: <DocsTabs />,
          footer: (
            <div className="side-foot">
              <a
                className="side-sponsor"
                href={SPONSORS_URL}
                target="_blank"
                rel="noreferrer noopener"
              >
                ♡ Sponsor
              </a>
              <span className="side-alpha mono">alpha</span>
            </div>
          ),
        }}
        containerProps={{ className: 'docs-layout', style: layoutStyle }}
      >
        {children}
      </DocsLayout>
    </RootProvider>
  );
}
