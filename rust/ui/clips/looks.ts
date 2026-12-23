export interface Camera {
  s: number
  tx: number
  ty: number
}

export interface Look {
  /** The part of the picture where the camera puts a control. */
  stage: { x: number; y: number; w: number; h: number }
  /** The largest zoom. */
  maxScale: number
  /** How long the camera moves. */
  cameraMs: number
  /** The camera on the whole window, and on the small tray window. */
  whole: Camera
  tray: Camera
  css: string
}

/** The guide: everything but the control goes dark, and a numbered label points at it. */
export const GUIDE: Look = {
  stage: { x: 0, y: 0, w: 1200, h: 750 },
  maxScale: 1.45,
  cameraMs: 950,
  whole: { s: 0.92, tx: 48, ty: 30 },
  tray: { s: 1.35, tx: -210, ty: -131 },
  css: `
    html.nf-filming body { transition: transform 900ms cubic-bezier(0.5, 0, 0.12, 1); }
    #nf-clip-ring {
      box-shadow: 0 0 0 2px rgba(255, 255, 255, 0.95), 0 0 0 3000px rgba(0, 0, 0, 0.66);
    }
    #nf-clip-caption {
      gap: 14px;
      padding: 13px 20px;
      border-radius: 14px;
      background: #fff;
      box-shadow: 0 18px 50px rgba(0, 0, 0, 0.6);
      color: #111;
      font-size: 25px;
      letter-spacing: -0.012em;
      transform: translateX(-50%);
      animation: nf-clip-caption 420ms cubic-bezier(0.2, 0.7, 0.2, 1) both;
    }
    @keyframes nf-clip-caption { from { opacity: 0; transform: translate(-50%, 12px); } }
    #nf-clip-caption b {
      display: grid;
      place-items: center;
      width: 32px;
      height: 32px;
      border-radius: 50%;
      background: #111;
      color: #fff;
      font-size: 17px;
      font-weight: 700;
    }
    #nf-clip-caption i {
      position: absolute;
      width: 18px;
      height: 18px;
      margin-left: -9px;
      border-radius: 4px;
      background: #fff;
      transform: rotate(45deg);
    }
    #nf-clip-caption.below i { top: -6px; }
    #nf-clip-caption.above i { bottom: -6px; }
  `,
}

/**
 * The README: large words above the window, like a film. While `nf-clip-open` is set, the window
 * stands at an angle beside the clip's title.
 */
export const README: Look = {
  stage: { x: 0, y: 150, w: 1200, h: 600 },
  maxScale: 1.55,
  cameraMs: 1300,
  whole: { s: 0.896, tx: 62, ty: 174 },
  tray: { s: 1.2, tx: -120, ty: 40 },
  css: `
    /* Flat: an animated picture leaves dirty blocks in a gradient. */
    html { background: #000 !important; }
    html[data-view='popover'] body { background: none; }
    html.nf-filming body { transition: transform 1250ms cubic-bezier(0.6, 0, 0.1, 1); }
    /* The window passes under the words. */
    html::after {
      content: '';
      position: fixed;
      pointer-events: none;
      inset: 0 0 auto;
      z-index: 2147483640;
      height: 178px;
      background: linear-gradient(#000 84%, transparent);
      transition: opacity 500ms ease;
    }
    html.nf-clip-open::after { opacity: 0; }
    #__nf_clip_cursor { transition: opacity 400ms ease; }
    html.nf-clip-open #__nf_clip_cursor { opacity: 0; }
    #nf-clip-ring { box-shadow: 0 0 46px 10px rgba(255, 255, 255, 0.2); }
    #nf-clip-caption {
      top: 44px;
      gap: 0.26em;
      color: #fff;
      font-size: 54px;
      font-weight: 650;
      letter-spacing: -0.035em;
      transform: translateX(-50%);
    }
    #nf-clip-caption span {
      animation: nf-clip-word 700ms cubic-bezier(0.2, 0.7, 0.2, 1) both;
      animation-delay: calc(200ms + var(--word) * 70ms);
    }
    @keyframes nf-clip-word {
      from { opacity: 0; filter: blur(14px); transform: translateY(16px); }
    }
    #nf-clip-caption.title {
      left: 60px;
      top: 50%;
      flex-wrap: wrap;
      width: 470px;
      font-size: 88px;
      line-height: 1;
      letter-spacing: -0.045em;
      transform: translateY(-50%);
    }
    /* The clip ends on its title and starts again with it. */
    #nf-clip-caption.still span { animation: none; }
  `,
}

/** The clips in the README and their titles there. */
export const README_TITLES: Record<string, string> = {
  'calibrate-measure': 'Measure your room',
  'eq-graphic': 'Shape it to your taste',
  'phone-pair': 'Use your phone',
  'tray-tabs': 'Keep it at hand',
}

/** What the recorder puts on the page, in both looks. */
export const BASE_CSS = `
  /* Notes about the browser preview are not part of the app. */
  .nf-mock-only { display: none !important; }
  /* The app scrolls inside its own panes. A zoomed page must not scroll as a whole. */
  html {
    height: 100%;
    overflow: clip !important;
    background: radial-gradient(120% 90% at 50% 0%, #3a3a3a, #161616 60%, #0c0c0c) !important;
  }
  /* The app is a window on a desk, and the camera moves over it. */
  html:not([data-view='popover']) body {
    overflow: clip;
    height: 100vh;
    border-radius: 16px;
    background: var(--nf-color-surface-base);
    box-shadow: 0 0 0 1px rgba(255, 255, 255, 0.16), 0 30px 90px rgba(0, 0, 0, 0.7);
  }
  /* Fixed: a zoomed body would let the browser scroll the page to an opened list. */
  html.nf-filming body {
    position: fixed;
    inset: 0;
    transform-origin: 0 0;
  }
  #__nf_clip_cursor {
    position: fixed;
    left: -3px;
    top: -2px;
    width: 30px;
    height: 30px;
    filter: drop-shadow(0 2px 5px rgba(0, 0, 0, 0.55));
    pointer-events: none;
    z-index: 2147483647;
    transform: translate3d(48px, 48px, 0);
  }
  #__nf_clip_cursor svg {
    display: block;
    width: 100%;
    height: 100%;
    transform-origin: 10% 7%;
    transition: transform 90ms ease;
  }
  #__nf_clip_cursor.nf-clip-down svg { transform: scale(0.82); }
  #nf-clip-caption {
    position: fixed;
    left: 50%;
    display: flex;
    align-items: center;
    font: 600 25px/1.25 'Inter Variable', Inter, system-ui, sans-serif;
    white-space: nowrap;
    pointer-events: none;
    z-index: 2147483646;
  }
  #nf-clip-ring {
    position: fixed;
    pointer-events: none;
    z-index: 2147483645;
    animation: nf-clip-ring 420ms cubic-bezier(0.2, 0.7, 0.2, 1) both;
  }
  @keyframes nf-clip-ring { from { opacity: 0; } }
  #nf-clip-caption.out, #nf-clip-ring.out { animation: nf-clip-out 220ms ease-in both; }
  @keyframes nf-clip-out { to { opacity: 0; } }
  .nf-clip-ripple {
    position: fixed;
    left: 0;
    top: 0;
    width: 36px;
    height: 36px;
    margin-left: -18px;
    margin-top: -18px;
    border-radius: 9999px;
    border: 2px solid rgba(255, 255, 255, 0.92);
    box-shadow: 0 0 8px rgba(0, 0, 0, 0.28);
    pointer-events: none;
    z-index: 2147483647;
    opacity: 0;
    animation: nf-clip-ripple 450ms ease-out forwards;
  }
  @keyframes nf-clip-ripple {
    from { transform: translate3d(var(--nf-x), var(--nf-y), 0) scale(0.4); opacity: 0.9; }
    to { transform: translate3d(var(--nf-x), var(--nf-y), 0) scale(1); opacity: 0; }
  }
`
