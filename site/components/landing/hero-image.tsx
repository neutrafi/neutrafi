'use client';

import { useEffect, useState } from 'react';
import { useTheme } from 'next-themes';

const DARK_SRC = '/landing/window-dark.webp';
const LIGHT_SRC = '/landing/window-light.webp';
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
          src={resolvedTheme === 'light' ? LIGHT_SRC : DARK_SRC}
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
      <source media="(prefers-color-scheme: light)" srcSet={LIGHT_SRC} />
      <img
        className="win"
        src={DARK_SRC}
        alt={ALT}
        width={1180}
        height={820}
        fetchPriority="high"
      />
    </picture>
  );
}
