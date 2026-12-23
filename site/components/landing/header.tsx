'use client';

import Link from 'next/link';
import { useEffect, useState } from 'react';
import { useTheme } from 'next-themes';

const tabs = [
  { id: 'features', label: 'Features' },
  { id: 'targets', label: 'Targets' },
  { id: 'plugin', label: 'Plugin' },
  { id: 'privacy', label: 'Privacy' },
  { id: 'status', label: 'Status' },
  { id: 'faq', label: 'FAQ' },
];

const menuLinks = [
  { label: 'Features', href: '#features' },
  { label: 'Targets', href: '#targets' },
  { label: 'How it works', href: '#how' },
  { label: 'Plugin', href: '#plugin' },
  { label: 'Privacy', href: '#privacy' },
  { label: 'Status', href: '#status' },
  { label: 'Changelog', href: '#changelog' },
  { label: 'FAQ', href: '#faq' },
  { label: 'Docs', href: '/docs/guide/' },
  { label: 'GitHub', href: 'https://github.com/neutrafi/neutrafi' },
  { label: 'Get started', href: '/docs/guide/' },
];

function GitHubIcon() {
  return (
    <svg className="i" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
      <path d="M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12" />
    </svg>
  );
}

function SunIcon() {
  return (
    <svg className="i" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
      <path d="M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10Zm0-5a1 1 0 0 1 1 1v1a1 1 0 1 1-2 0V3a1 1 0 0 1 1-1Zm0 17a1 1 0 0 1 1 1v1a1 1 0 1 1-2 0v-1a1 1 0 0 1 1-1ZM4 11h1a1 1 0 1 1 0 2H4a1 1 0 1 1 0-2Zm15 0h1a1 1 0 1 1 0 2h-1a1 1 0 1 1 0-2ZM6.34 4.93a1 1 0 0 1 1.41 0l.71.7a1 1 0 0 1-1.42 1.42l-.7-.71a1 1 0 0 1 0-1.41Zm10.62 10.62a1 1 0 0 1 1.42 0l.7.7a1 1 0 0 1-1.41 1.42l-.71-.71a1 1 0 0 1 0-1.41ZM19.07 4.93a1 1 0 0 1 0 1.41l-.7.71a1 1 0 0 1-1.42-1.42l.71-.7a1 1 0 0 1 1.41 0ZM8.46 15.54a1 1 0 0 1 0 1.41l-.71.71a1 1 0 0 1-1.41-1.42l.7-.7a1 1 0 0 1 1.42 0Z" />
    </svg>
  );
}

function MoonIcon() {
  return (
    <svg className="i" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
      <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79Z" />
    </svg>
  );
}

function MenuIcon() {
  return (
    <svg className="i" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path d="M4 8h16M4 16h16" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
    </svg>
  );
}

export function Header() {
  const { resolvedTheme, setTheme } = useTheme();
  const [mounted, setMounted] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const [scrolled, setScrolled] = useState(false);
  const [activeSection, setActiveSection] = useState<string | null>(null);

  useEffect(() => {
    setMounted(true);
  }, []);

  useEffect(() => {
    let raf = 0;
    const update = () => {
      raf = 0;
      const y = window.scrollY;
      setScrolled(y > 24);
      if (y < 120) setActiveSection(null);
    };
    const onScroll = () => {
      if (raf) return;
      raf = window.requestAnimationFrame(update);
    };
    update();
    window.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      window.removeEventListener('scroll', onScroll);
      if (raf) window.cancelAnimationFrame(raf);
    };
  }, []);

  useEffect(() => {
    const sections = tabs
      .map((tab) => document.getElementById(tab.id))
      .filter((section): section is HTMLElement => section !== null);
    if (sections.length === 0 || !('IntersectionObserver' in window)) return;

    const observer = new IntersectionObserver(
      (entries) => {
        if (window.scrollY < 120) {
          setActiveSection(null);
          return;
        }
        for (const entry of entries) {
          if (entry.isIntersecting) {
            setActiveSection(entry.target.id);
          }
        }
      },
      { rootMargin: '-40% 0px -55% 0px', threshold: 0 },
    );
    sections.forEach((section) => observer.observe(section));
    return () => observer.disconnect();
  }, []);

  const closeMenu = () => setMenuOpen(false);
  const headerClass = scrolled ? 'scrolled' : undefined;

  return (
    <header className={headerClass} id="landing-header">
      <div className="wrap bar">
        <Link className="brand glass" href="/">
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
          Neutrafi
        </Link>
        <nav className="tabs glass" aria-label="Site">
          {tabs.map((tab) => (
            <a
              key={tab.id}
              href={`#${tab.id}`}
              className={activeSection === tab.id ? 'on' : undefined}
              aria-current={activeSection === tab.id ? 'location' : undefined}
            >
              {tab.label}
            </a>
          ))}
          <Link href="/docs/guide/">Docs</Link>
        </nav>
        <div className="actions">
          <a
            className="round glass gh"
            href="https://github.com/neutrafi/neutrafi"
            aria-label="GitHub"
          >
            <GitHubIcon />
          </a>
          <button
            className="round glass"
            type="button"
            aria-label="Switch theme"
            style={{ color: 'inherit' }}
            onClick={() => setTheme(resolvedTheme === 'dark' ? 'light' : 'dark')}
          >
            {mounted ? (
              resolvedTheme === 'dark' ? (
                <MoonIcon />
              ) : (
                <SunIcon />
              )
            ) : (
              <span className="i" aria-hidden="true" />
            )}
          </button>
          <Link className="btn primary" href="/docs/guide/">
            Get started
          </Link>
          <button
            className="round glass menu"
            type="button"
            aria-label="Menu"
            aria-expanded={menuOpen}
            aria-controls="landing-menu"
            style={{ color: 'inherit' }}
            onClick={() => setMenuOpen((open) => !open)}
          >
            <MenuIcon />
          </button>
        </div>
      </div>
      {menuOpen && (
        <nav id="landing-menu" className="mobile-panel glass" aria-label="Site menu">
          {menuLinks.map((link) =>
            link.href.startsWith('/') ? (
              <Link key={link.label} href={link.href} onClick={closeMenu}>
                {link.label}
              </Link>
            ) : (
              <a key={link.label} href={link.href} onClick={closeMenu}>
                {link.label}
              </a>
            ),
          )}
        </nav>
      )}
    </header>
  );
}
