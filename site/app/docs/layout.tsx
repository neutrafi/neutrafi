import { source } from '@/lib/source';
import { DocsLayout } from 'fumadocs-ui/layouts/docs';
import { baseOptions } from '@/lib/layout.shared';
import { DocsTabs } from '@/components/docs/docs-tabs';

const layoutStyle = {
  gridTemplate: '"sidebar main toc" 1fr / 288px minmax(0, 1fr) 232px',
  alignItems: 'start',
} as React.CSSProperties;

export default function Layout({ children }: LayoutProps<'/docs'>) {
  return (
    <DocsLayout
      tree={source.getPageTree()}
      {...baseOptions()}
      sidebar={{
        collapsible: false,
        banner: <DocsTabs />,
        footer: <span className="side-alpha mono">alpha</span>,
      }}
      containerProps={{ className: 'docs-layout', style: layoutStyle }}
    >
      {children}
    </DocsLayout>
  );
}
