'use client';

import { useEffect, useState } from 'react';
import { useTheme } from 'next-themes';

const srcSet = (scheme: 'dark' | 'light') =>
  `/landing/window-${scheme}-small.webp 1180w, /landing/window-${scheme}.webp 2360w`;
const SIZES = '(max-width: 860px) calc(100vw - 40px), (max-width: 1240px) 78vw, 940px';
const ALT = 'Neutrafi main window: Correction for Studio room, master volume 68%';

/**
 * Renders a single `<picture>` matching `prefers-color-scheme` on initial load
 * so browsers only fetch one hero screenshot (~400 KB saved), while still
 * switching cleanly when the user overrides the theme via the header toggle.
 */
export function HeroWindowImage() {
  const { theme, resolvedTheme } = useTheme();
  const [mounted, setMounted] = useState(false);

  useEffect(() => {
    setMounted(true);
  }, []);

  if (mounted && theme && theme !== 'system' && resolvedTheme) {
    return (
      <picture className="win-pic">
        <img
          className="win"
          srcSet={srcSet(resolvedTheme === 'light' ? 'light' : 'dark')}
          sizes={SIZES}
          src={`/landing/window-${resolvedTheme === 'light' ? 'light' : 'dark'}.webp`}
          alt={ALT}
          width={1180}
          height={820}
          fetchPriority="high"
        />
      </picture>
    );
  }

  return (
    <picture className="win-pic">
      <source media="(prefers-color-scheme: light)" srcSet={srcSet('light')} sizes={SIZES} />
      <img
        className="win"
        srcSet={srcSet('dark')}
        sizes={SIZES}
        src="/landing/window-dark.webp"
        alt={ALT}
        width={1180}
        height={820}
        fetchPriority="high"
      />
    </picture>
  );
}
