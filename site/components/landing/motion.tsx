'use client';

import { useEffect } from 'react';

const STAGGER_MS = 60;
const MAX_DELAY_MS = 300;

/**
 * Keeps `.in` on the `.landing .rise` elements that are on the screen, so they come in again from
 * the bottom or, marked with `.above`, from the top. Without JS nothing is hidden: that only
 * applies under html.js.
 */
export function LandingMotion() {
  useEffect(() => {
    const elements = document.querySelectorAll<HTMLElement>('.landing .rise');
    if (!('IntersectionObserver' in window)) {
      elements.forEach((element) => element.classList.add('in'));
      return;
    }

    const observer = new IntersectionObserver(
      (entries) => {
        let delay = 0;
        for (const { target, isIntersecting, boundingClientRect } of entries) {
          const element = target as HTMLElement;
          if (isIntersecting) {
            element.style.setProperty('--d', `${delay}ms`);
            delay = Math.min(delay + STAGGER_MS, MAX_DELAY_MS);
          } else {
            element.classList.toggle('above', boundingClientRect.top < 0);
          }
          element.classList.toggle('in', isIntersecting);
        }
      },
      // The header covers the top edge.
      { rootMargin: '-72px 0px -5% 0px' },
    );

    elements.forEach((element) => observer.observe(element));
    return () => observer.disconnect();
  }, []);

  return null;
}
