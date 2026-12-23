import type { Metadata } from 'next';
import Link from 'next/link';
import './(home)/landing.css';

export const metadata: Metadata = {
  title: 'Page not found',
  description: 'The requested page could not be found on neutrafi.com.',
  robots: {
    index: false,
    follow: true,
  },
};

export default function NotFound() {
  return (
    <div className="landing">
      <main className="hero wrap" style={{ minHeight: '72vh', display: 'grid', alignContent: 'center' }}>
        <span className="chip glass mono" style={{ justifySelf: 'center' }}>
          <b>404</b> Page not found
        </span>
        <h1>Nothing plays at this address.</h1>
        <p className="lede">
          That page may have moved or never existed. Head back home or open the documentation.
        </p>
        <div className="ctas">
          <Link className="btn primary" href="/">
            Back home
          </Link>
          <Link className="btn glass" href="/docs/guide/">
            Read the docs
          </Link>
        </div>
      </main>
    </div>
  );
}
