/** @type {import('tailwindcss').Config} */
import animate from 'tailwindcss-animate'

export default {
  darkMode: ['selector', '[data-mode="dark"]'],
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    container: {
      center: true,
      padding: '1.5rem',
      screens: { '2xl': '1280px' },
    },
    extend: {
      colors: {
        border: 'var(--nf-color-border-default)',
        input: 'var(--nf-color-border-strong)',
        ring: 'var(--accent-focus)',
        background: 'var(--nf-color-surface-base)',
        foreground: 'var(--nf-color-text-primary)',
        primary: {
          DEFAULT: 'var(--accent)',
          foreground: 'var(--accent-fg)',
        },
        secondary: {
          DEFAULT: 'var(--nf-color-action-secondary-bg)',
          foreground: 'var(--nf-color-action-secondary-fg)',
        },
        destructive: {
          DEFAULT: 'var(--nf-color-action-destructive-bg)',
          foreground: 'var(--nf-color-action-destructive-fg)',
        },
        muted: {
          DEFAULT: 'var(--nf-color-surface-sunken)',
          foreground: 'var(--nf-color-text-secondary)',
        },
        accent: {
          DEFAULT: 'var(--nf-color-action-ghost-bg-hover)',
          foreground: 'var(--nf-color-action-ghost-fg)',
        },
        popover: {
          DEFAULT: 'var(--nf-color-surface-overlay)',
          foreground: 'var(--nf-color-text-primary)',
        },
        card: {
          DEFAULT: 'var(--nf-color-surface-raised)',
          foreground: 'var(--nf-color-text-primary)',
        },
        brand: {
          DEFAULT: 'var(--accent)',
          hover: 'var(--accent-hover)',
          pressed: 'var(--accent-pressed)',
          fg: 'var(--accent-fg)',
          subtle: 'var(--accent-subtle)',
        },
        live: 'var(--nf-color-feedback-live)',
        warning: 'var(--nf-color-feedback-warning)',
        danger: 'var(--nf-color-feedback-danger)',
        measuring: 'var(--nf-color-feedback-measuring)',
      },
      borderRadius: {
        lg: 'var(--nf-radius-card)',
        panel: 'var(--nf-radius-panel)',
        card: 'var(--nf-radius-card)',
        popover: 'var(--nf-radius-popover)',
        dialog: 'var(--nf-radius-dialog)',
        window: 'var(--nf-radius-window)',
        osd: 'var(--nf-radius-osd)',
        control: 'var(--nf-radius-control)',
        field: 'var(--nf-radius-field)',
        chip: 'var(--nf-radius-chip)',
        badge: 'var(--nf-radius-badge)',
      },
      fontFamily: {
        sans: 'var(--nf-font-sans)',
        display: 'var(--nf-font-display)',
        mono: 'var(--nf-font-mono)',
      },
      boxShadow: {
        raised: 'var(--nf-shadow-raised)',
        card: 'var(--nf-shadow-card)',
        overlay: 'var(--nf-shadow-overlay)',
        dialog: 'var(--nf-shadow-dialog)',
        hud: 'var(--nf-shadow-hud)',
      },
      keyframes: {
        'accordion-down': {
          from: { height: '0' },
          to: { height: 'var(--radix-accordion-content-height)' },
        },
        'accordion-up': {
          from: { height: 'var(--radix-accordion-content-height)' },
          to: { height: '0' },
        },
        'nf-fade-in': {
          from: { opacity: '0' },
          to: { opacity: '1' },
        },
        'nf-rise-in': {
          from: { opacity: '0', transform: 'translateY(4px)' },
          to: { opacity: '1', transform: 'translateY(0)' },
        },
      },
      animation: {
        'accordion-down': 'accordion-down 0.2s ease-out',
        'accordion-up': 'accordion-up 0.2s ease-out',
        'nf-fade-in': 'nf-fade-in var(--nf-duration-base) var(--nf-ease-standard)',
        'nf-rise-in': 'nf-rise-in var(--nf-duration-base) var(--nf-ease-standard)',
      },
    },
  },
  plugins: [animate],
}
