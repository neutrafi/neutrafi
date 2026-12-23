'use client';

import { useEffect } from 'react';

const STAGGER_MS = 60;
const MAX_DELAY_MS = 300;

/**
 * Adds `.in` to `.landing .rise` elements once they enter the viewport.
 * Elements stay visible when JS is off because hiding only applies under html.js.
 */
export function LandingMotion() {
  useEffect(() => {
    const elements = Array.from(document.querySelectorAll<HTMLElement>('.landing .rise'));
    if (elements.length === 0) return;

    if (!('IntersectionObserver' in window)) {
      elements.forEach((element) => element.classList.add('in'));
      return;
    }

    // Read every position first, then reveal in one write pass.
    const vh = window.innerHeight;
    const visible: HTMLElement[] = [];
    const pending: HTMLElement[] = [];
    for (const element of elements) {
      if (element.getBoundingClientRect().top < vh * 0.94) visible.push(element);
      else pending.push(element);
    }
    for (const element of visible) element.classList.add('in');
    if (pending.length === 0) return;

    const observer = new IntersectionObserver(
      (entries) => {
        const entering = entries
          .filter((entry) => entry.isIntersecting)
          .map((entry) => entry.target as HTMLElement)
          .sort((a, b) =>
            a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1,
          );
        entering.forEach((element, index) => {
          observer.unobserve(element);
          element.style.setProperty('--d', `${Math.min(index * STAGGER_MS, MAX_DELAY_MS)}ms`);
          element.classList.add('in');
        });
      },
      { rootMargin: '0px 0px -4% 0px', threshold: 0.01 },
    );

    for (const element of pending) observer.observe(element);
    return () => observer.disconnect();
  }, []);

  return null;
}
