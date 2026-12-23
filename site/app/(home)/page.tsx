import type { Metadata } from 'next';
import Link from 'next/link';
import { Header } from '@/components/landing/header';
import { HeroWindowImage } from '@/components/landing/hero-image';
import { LandingMotion } from '@/components/landing/motion';
import { Icon } from '@/components/icon';
import { targetCards, alsoTargets } from '@/lib/targets';
import { illustrationPaths } from '@/lib/illustration';
import { getChangelogEntries, CHANGELOG_URL } from '@/lib/changelog';
import { GITHUB_URL, SITE_NAME, SPONSORS_URL, absoluteUrl } from '@/lib/site';
import faqData from '@/content/faq.json';
import './landing.css';
import './motion.css';

export const metadata: Metadata = {
  alternates: {
    canonical: '/',
  },
};

const bars = ['40%', '62%', '80%', '55%', '48%', '66%', '72%', '58%', '44%', '36%'];

type FaqItem = { q: string; a: string };

const faq = faqData as FaqItem[];

const targetAxis = {
  x: [24, 80, 104, 160, 184, 239.5],
  y: 45,
};

const howAxis = [28, 93, 187, 252];

const featureCards = [
  {
    className: 'card glass w3',
    viz: 'bars',
    icon: 'eq-parametric' as const,
    title: 'System-wide EQ',
    text: 'A 10-band graphic EQ or up to 16 parametric bands, with a preamp. Imports and exports an Equalizer APO subset.',
  },
  {
    className: 'card glass w3',
    viz: 'knob',
    icon: 'room' as const,
    title: 'Room correction',
    text: 'Sine-sweep measurement, impulse-response analysis and an IIR Correction designer. Verify it with one more measurement.',
  },
  {
    className: 'card glass w2',
    viz: null,
    icon: 'headphones' as const,
    title: 'Headphone correction',
    text: 'Import AutoEQ-style or CSV files you supply. No headphone correction files are bundled.',
  },
  {
    className: 'card glass w2',
    viz: null,
    icon: 'app-window' as const,
    title: 'Monitor Correction',
    text: 'Your Profile inside the DAW, as a CLAP plugin with VST3 and AU wrappers.',
  },
  {
    className: 'card glass w2',
    viz: null,
    icon: 'mobile' as const,
    title: 'Phone as mic',
    text: 'The iOS and Android companion pairs over your local network with pinned TLS.',
  },
  {
    className: 'card glass w2',
    viz: null,
    icon: 'speaker' as const,
    title: 'A sound for each output',
    text: 'Speakers and headphones keep their own Correction, Target and EQ, and switch with the output.',
  },
  {
    className: 'card glass w2',
    viz: null,
    icon: 'eq-graphic' as const,
    title: 'App volumes',
    text: 'Set a level or a mute for each app, on macOS 14.4 or newer, Windows and Linux.',
  },
  {
    className: 'card glass w2',
    viz: null,
    icon: 'shortcut' as const,
    title: 'Always in reach',
    text: 'Switch the output or the Profile from the tray, with a system-wide shortcut or with the neutrafi command.',
  },
];

function HowAxes() {
  return (
    <>
      {howAxis.map((x) => (
        <line key={x} className="gl" x1={x} y1="0" x2={x} y2="110" />
      ))}
      <line className="gl" x1="0" y1="55.0" x2="280" y2="55.0" />
    </>
  );
}

export default function HomePage() {
  const changelogEntries = getChangelogEntries();
  const homeUrl = absoluteUrl('/');
  const jsonLd = {
    '@context': 'https://schema.org',
    '@graph': [
      {
        '@type': 'SoftwareApplication',
        name: SITE_NAME,
        description:
          'Open-source system-wide EQ for macOS, Windows and Linux with room correction, AutoEQ headphone import, Equalizer APO text, CLAP/VST3/AU plugin, and phone mic companion.',
        operatingSystem: 'macOS 14.2+, Windows 11, Linux',
        applicationCategory: 'MultimediaApplication',
        license: `${GITHUB_URL}/blob/main/LICENSE`,
        url: homeUrl,
        codeRepository: GITHUB_URL,
        offers: {
          '@type': 'Offer',
          price: '0',
          priceCurrency: 'USD',
        },
      },
      {
        '@type': 'WebSite',
        name: SITE_NAME,
        url: homeUrl,
      },
      {
        '@type': 'FAQPage',
        mainEntity: faq.map((item) => ({
          '@type': 'Question',
          name: item.q,
          acceptedAnswer: {
            '@type': 'Answer',
            text: item.a,
          },
        })),
      },
    ],
  };

  return (
    <div className="landing">
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(jsonLd) }}
      />
      <Header />

      <main>
        <section className="hero wrap">
          <span className="chip glass mono">
            <b>ALPHA</b> Open source · macOS, Windows, Linux
          </span>
          <h1>One Correction for everything you play.</h1>
          <p className="lede">
            A system-wide EQ with room and headphone correction. Measure with your phone. Hear it in
            every app and in your DAW.
          </p>
          <div className="ctas">
            <Link className="btn primary" href="/docs/guide/">
              Get started
            </Link>
            <a className="btn glass" href={GITHUB_URL}>
              View on GitHub
            </a>
          </div>
        </section>

        <div className="stage">
          <HeroWindowImage />
          <img
            className="pop only-dark"
            src="/landing/popover-dark.webp"
            alt="Neutrafi menu-bar popover"
            width={360}
            height={520}
            loading="lazy"
          />
          <img
            className="pop only-light"
            src="/landing/popover-light.webp"
            alt="Neutrafi menu-bar popover"
            width={360}
            height={520}
            loading="lazy"
          />
        </div>
      <div className="wrap">
        <div className="path glass rise" aria-label="Signal path">
          <span>Apps</span>
          <i>›</i>
          <span>Correction</span>
          <i>›</i>
          <span>EQ</span>
          <i>›</i>
          <span>Safety</span>
          <i>›</i>
          <span>Output</span>
        </div>
      </div>

      <section className="sect wrap" id="features">
        <div className="head rise">
          <p className="kicker mono">FEATURES</p>
          <h2>Everything on one signal path.</h2>
          <p>Every change to your sound happens on one of five stages, so you always know what you hear.</p>
        </div>
        <div className="bento">
          {featureCards.map((card) => (
            <div key={card.title} className={`${card.className} rise`}>
              {card.viz === 'bars' ? (
                <div className="viz">
                  <div className="bars">
                    {bars.map((height, index) => (
                      <b
                        key={height}
                        style={{ height, '--i': index } as React.CSSProperties}
                      />
                    ))}
                  </div>
                </div>
              ) : null}
              {card.viz === 'knob' ? (
                <div className="viz">
                  <div className="knob" />
                </div>
              ) : null}
              <div className="ic glass">
                <Icon name={card.icon} />
              </div>
              <h3>{card.title}</h3>
              <p>{card.text}</p>
            </div>
          ))}
        </div>
      </section>

      <section className="sect wrap" id="how">
        <div className="head rise">
          <p className="kicker mono">HOW ROOM CORRECTION WORKS</p>
          <h2>Measure, correct, verify.</h2>
        </div>
        <div className="howA">
          <div className="card glass rise">
            <span className="n">01 · MEASURE</span>
            <svg viewBox="0 0 280 110" aria-hidden="true">
              <HowAxes />
              <path className="chirp" pathLength={1} d={illustrationPaths.chirp} />
            </svg>
            <h3>Measure</h3>
            <p>
              Your phone becomes the mic. Sine sweeps play while you move between spots, and each
              spot is captured when you hold still.
            </p>
          </div>
          <div className="card glass rise">
            <span className="n">02 · CORRECT</span>
            <svg viewBox="0 0 280 110" aria-hidden="true">
              <HowAxes />
              <path className="meas" pathLength={1} d={illustrationPaths.measured} />
              <path className="corr" pathLength={1} d={illustrationPaths.correction} />
            </svg>
            <h3>Correct</h3>
            <p>
              Neutrafi reads the impulse response and designs a Correction toward your Target,
              within safe boost and cut limits.
            </p>
          </div>
          <div className="card glass rise">
            <span className="n">03 · VERIFY</span>
            <svg viewBox="0 0 280 110" aria-hidden="true">
              <HowAxes />
              <path className="meas" pathLength={1} d={illustrationPaths.measured} />
              <path className="tgt" d={illustrationPaths.target} />
              <path className="res" pathLength={1} d={illustrationPaths.corrected} />
            </svg>
            <h3>Verify</h3>
            <p>
              Measure once more with Neutrafi on. Hold <span className="kbd">B</span> to bypass
              and hear the difference.
            </p>
          </div>
        </div>
      </section>

      <section className="sect wrap" id="targets">
        <div className="head rise">
          <p className="kicker mono">TARGETS</p>
          <h2>Choose the sound you correct toward.</h2>
          <p>
            Cards from listening research and studio standards, each with its source, plus a few of
            Neutrafi’s own. Compare two on whatever is playing before you apply.
          </p>
        </div>
        <div className="tgrid">
          {targetCards.map((card) => (
            <div
              key={card.name}
              className={`tcard glass rise${card.selected ? ' on' : ''}${card.own ? ' own' : ''}`}
            >
              <svg className="g" viewBox="0 0 240 90" aria-hidden="true">
                {targetAxis.x.map((x) => (
                  <line key={x} className="gl" x1={x} y1="0" x2={x} y2="90" />
                ))}
                <line className="gl z" x1="0" y1={targetAxis.y} x2="240" y2={targetAxis.y} />
                <path className="c" pathLength={1} d={card.path} />
              </svg>
              <h3>{card.name}</h3>
              <p>{card.description}</p>
              <div className="src mono">{card.source}</div>
            </div>
          ))}
        </div>
        <div className="also rise">
          <span className="l">Also</span>
          {alsoTargets.map((target) => (
            <span key={target} className="pillchip glass">
              {target}
            </span>
          ))}
        </div>
      </section>

      <section className="sect wrap" id="plugin">
        <div className="head rise">
          <p className="kicker mono">PLUGIN + PHONE</p>
          <h2>Your Profile goes where you work.</h2>
        </div>
        <div className="duo">
          <div className="panel glass rise">
            <p className="kicker mono">MONITOR CORRECTION</p>
            <h3>The same Correction inside your DAW.</h3>
            <p className="d">
              The plugin loads your desktop Profile, so mixes go through the room you measured.
            </p>
            <ul className="ticks">
              <li>CLAP, with VST3 and AU wrappers on macOS</li>
              <li>Strength, output trim, mono and L/R solo</li>
              <li>Warns when the desktop app corrects the sound too</li>
            </ul>
            <img
              className="plug"
              src="/landing/plugin.webp"
              alt="Neutrafi Monitor Correction plugin editor"
              width={1520}
              height={960}
              loading="lazy"
            />
          </div>
          <div className="panel glass rise">
            <p className="kicker mono">PHONE COMPANION</p>
            <h3>Your phone is the mic and the remote.</h3>
            <p className="d">
              Pair by QR code over your local network. The phone shows each measurement step, so you
              can answer it from your seat.
            </p>
            <img
              className="phone2 only-dark"
              src="/landing/phone-target-dark.webp"
              alt="Phone app: Choose your target"
              width={780}
              height={1280}
              loading="lazy"
            />
            <img
              className="phone2 only-light"
              src="/landing/phone-target-light.webp"
              alt="Phone app: Choose your target"
              width={780}
              height={1280}
              loading="lazy"
            />
          </div>
        </div>
      </section>

      <section className="sect wrap" id="privacy">
        <div className="head rise">
          <p className="kicker mono">PRIVACY</p>
          <h2>Local by design.</h2>
        </div>
        <div className="privA">
          <div className="dia glass rise">
            <svg
              viewBox="0 0 640 300"
              role="img"
              aria-label="Network diagram: computer and phone connect with pinned TLS on your local network. Cloud is not used."
            >
              <rect
                x="20"
                y="30"
                width="420"
                height="240"
                rx="28"
                fill="none"
                stroke="currentColor"
                strokeOpacity=".3"
                strokeDasharray="6 6"
              />
              <text className="s" x="230" y="60">
                YOUR LOCAL NETWORK
              </text>
              <rect x="60" y="110" width="150" height="110" rx="22" className="nd" />
              <text x="135" y="160">
                Computer
              </text>
              <text className="s" x="135" y="184">
                desktop app
              </text>
              <rect x="290" y="110" width="110" height="110" rx="22" className="nd" />
              <text x="345" y="160">
                Phone
              </text>
              <text className="s" x="345" y="184">
                mic + remote
              </text>
              <line
                x1="210"
                y1="165"
                x2="290"
                y2="165"
                className="tls"
                pathLength={1}
                stroke="#30D158"
                strokeWidth="2.5"
              />
              <g className="lock">
                <circle
                  cx="250"
                  cy="165"
                  r="15"
                  className="lkc"
                  stroke="#30D158"
                  strokeWidth="2"
                />
                <path
                  d="M245 165v-3a5 5 0 0 1 10 0v3m-12 0h14v9h-14z"
                  fill="none"
                  stroke="#30D158"
                  strokeWidth="1.6"
                />
              </g>
              <text className="s" x="250" y="250">
                pinned TLS
              </text>
              <rect
                x="490"
                y="120"
                width="120"
                height="90"
                rx="45"
                fill="none"
                className="cl"
                strokeDasharray="4 5"
              />
              <text x="550" y="162" className="dim">
                Cloud
              </text>
              <text className="s" x="550" y="184">
                not used
              </text>
              <line
                x1="440"
                y1="165"
                x2="490"
                y2="165"
                className="cl"
                strokeDasharray="3 5"
              />
              <path
                className="x"
                d="M458 156l14 18m0-18-14 18"
                stroke="#FF6961"
                strokeWidth="2.5"
                strokeLinecap="round"
              />
            </svg>
          </div>
          <div className="st">
            <div className="glass rise">
              <b>No account</b>
              <span>Nothing to sign up for.</span>
            </div>
            <div className="glass rise">
              <b>No telemetry</b>
              <span>The app has no analytics and no crash uploader.</span>
            </div>
            <div className="glass rise">
              <b>Playback stays in memory</b>
              <span>Processed on your computer, never uploaded. Measurements stay local until cleared.</span>
            </div>
          </div>
        </div>
      </section>

      <section className="sect wrap" id="status">
        <div className="head rise">
          <p className="kicker mono">STATUS + OPEN SOURCE</p>
          <h2>An honest alpha, built in the open.</h2>
        </div>
        <div className="statA">
          <div className="glass rise">
            <h3>
              <span className="state ok">Built</span>
              <em>4</em>
            </h3>
            <div className="it glass">
              Desktop app<span>macOS 14.2+, Windows 11, Linux</span>
            </div>
            <div className="it glass">
              Monitor Correction plugin<span>CLAP; VST3 and AU on macOS</span>
            </div>
            <div className="it glass">
              Phone companion<span>iOS and Android</span>
            </div>
            <div className="it glass">
              Room measurement and Verify<span>phone or wired mic</span>
            </div>
          </div>
          <div className="glass rise">
            <h3>
              <span className="state wait">Being verified</span>
              <em>3</em>
            </h3>
            <div className="it glass">
              Audio hardware<span>no device qualified yet</span>
            </div>
            <div className="it glass">
              Plugin in real DAWs<span>not verified on hardware</span>
            </div>
            <div className="it glass">
              Phone mics<span>not verified on real phones</span>
            </div>
          </div>
          <div className="glass rise">
            <h3>
              <span className="state no">Not yet</span>
              <em>1</em>
            </h3>
            <div className="it glass">
              Installers<span>no signed or notarized builds</span>
            </div>
          </div>
        </div>
        <div className="licbar glass rise">
          <span className="mono">AGPL-3.0-only</span>
          <small>desktop app, engine, plugin</small>
          <span className="mono">MIT OR Apache-2.0</span>
          <small>phone app, protocol crate</small>
          <div className="lic-actions">
            <a className="btn glass" href={SPONSORS_URL} target="_blank" rel="noreferrer noopener">
              ♡ Sponsor
            </a>
            <a className="btn primary" href={GITHUB_URL}>
              View on GitHub
            </a>
          </div>
        </div>
        <div className="sustain glass rise">
          <div>
            <p className="kicker mono">OPEN SOURCE SUSTAINABILITY</p>
            <h3>Help keep Neutrafi independent.</h3>
            <p>
              Sponsorship funds Apple Developer notarization, test audio hardware and measurement
              microphones.
            </p>
          </div>
          <a className="btn glass" href={SPONSORS_URL} target="_blank" rel="noreferrer noopener">
            ♡ Sponsor on GitHub
          </a>
        </div>
      </section>

      <section className="sect wrap" id="changelog">
        <div className="head rise">
          <p className="kicker mono">WHAT’S NEW</p>
          <h2>Changelog</h2>
        </div>
        <div className="clA">
          <span className="node" />
          <div className="rel rise">
            <h3>Unreleased</h3>
            <span className="badge glass mono" style={{ color: 'var(--text2)' }}>
              alpha
            </span>
            <a href={CHANGELOG_URL}>Full changelog ↗</a>
          </div>
          {changelogEntries.map((entry, index) => (
            <div className="ent glass rise" key={`${entry.kind}-${index}`}>
              <span
                className={`badge ${entry.kind === 'ADDED' ? 'add' : entry.kind === 'CHANGED' ? 'chg' : 'fix'}`}
              >
                {entry.kind}
              </span>
              <span>{entry.text}</span>
            </div>
          ))}
        </div>
      </section>

      <section className="sect wrap" id="faq">
        <div className="faqA">
          <div className="lh rise">
            <p className="kicker mono">FAQ</p>
            <h2>Questions, answered.</h2>
            <p>The short version. The docs have the details.</p>
            <div className="help glass">
              <b>Still stuck?</b>
              <Link href="/docs/guide/troubleshooting">Troubleshooting</Link>
              <a href="https://github.com/neutrafi/neutrafi/discussions">Ask in Discussions</a>
              <a href="https://github.com/neutrafi/neutrafi/issues/new/choose">Report a bug</a>
            </div>
          </div>
          <div className="faq">
            {faq.map((item, index) => (
              <details key={item.q} className="glass rise" open={index === 0}>
                <summary>{item.q}</summary>
                <p>{item.a}</p>
              </details>
            ))}
          </div>
        </div>
      </section>

      <section className="closing wrap rise">
        <h2>Try the alpha.</h2>
        <p>Build it from source on macOS, Windows or Linux.</p>
        <div className="ctas">
          <Link className="btn primary" href="/docs/guide/">
            Get started
          </Link>
          <a className="btn glass" href={GITHUB_URL}>
            View on GitHub
          </a>
        </div>
      </section>
      </main>

      <footer>
        <div className="wrap">
          <p>
            © 2026 Neutrafi contributors · AGPL-3.0-only · The phone companion and{' '}
            <span className="mono">nf-remote-proto</span> are MIT OR Apache-2.0.
          </p>
          <nav aria-label="Footer">
            <Link href="/docs/guide/">Docs</Link>
            <a href={GITHUB_URL}>GitHub</a>
            <a href={SPONSORS_URL} target="_blank" rel="noreferrer noopener">
              Sponsor
            </a>
            <a href={`${GITHUB_URL}/blob/main/SECURITY.md`}>Security</a>
            <a href={`${GITHUB_URL}/blob/main/CONTRIBUTING.md`}>Contributing</a>
          </nav>
        </div>
      </footer>

      <LandingMotion />
    </div>
  );
}
