'use client';

import Link from 'next/link';
import { usePathname } from 'next/navigation';

const tabs = [
  { label: 'Guide', href: '/docs/guide', prefix: '/docs/guide' },
  { label: 'Developers', href: '/docs/developers', prefix: '/docs/developers' },
];

export function DocsTabs() {
  const pathname = usePathname() ?? '';
  return (
    <nav className="docs-seg glass" aria-label="Documentation sections">
      {tabs.map((tab) => {
        const active = pathname === tab.prefix || pathname.startsWith(`${tab.prefix}/`);
        return (
          <Link
            key={tab.href}
            href={tab.href}
            className={active ? 'on' : undefined}
            aria-current={active ? 'page' : undefined}
          >
            {tab.label}
          </Link>
        );
      })}
    </nav>
  );
}
