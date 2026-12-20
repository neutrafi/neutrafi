'use client';

import { useEffect } from 'react';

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

    // Reveal anything already visible or above the fold without waiting on observer callbacks.
    const vh = window.innerHeight;
    const pending: HTMLElement[] = [];
    for (const element of elements) {
      if (element.getBoundingClientRect().top < vh * 0.94) {
        element.classList.add('in');
      } else {
        pending.push(element);
      }
    }
    if (pending.length === 0) return;

    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            entry.target.classList.add('in');
            observer.unobserve(entry.target);
          }
        }
      },
      { rootMargin: '0px 0px -4% 0px', threshold: 0.01 },
    );

    pending.forEach((element) => observer.observe(element));
    return () => observer.disconnect();
  }, []);

  return null;
}
