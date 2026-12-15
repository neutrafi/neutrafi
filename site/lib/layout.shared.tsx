import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';

export function baseOptions(): BaseLayoutProps {
  return {
    nav: {
      title: (
        <span className="docs-brand">
          <span className="tile">
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path
                d="M3 12c2-7 4-7 4.5-3.5S10 19 12 12s4-7 4.5-3.5S19 19 21 12"
                fill="none"
                stroke="#fff"
                strokeWidth="2.4"
                strokeLinecap="round"
              />
            </svg>
          </span>
          <span className="docs-brand-name">Neutrafi</span>
          <small>Docs</small>
        </span>
      ),
    },
    githubUrl: 'https://github.com/neutrafi/neutrafi',
  };
}
