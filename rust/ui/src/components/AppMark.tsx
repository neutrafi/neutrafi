export function AppMark({ className, size = 18 }: { className?: string; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden="true"
      focusable="false"
      className={className}
    >
      <circle cx="12" cy="12" r="8.5" stroke="var(--accent)" strokeWidth="1.6" />
      <path
        d="M5.5 14.2c2.3-4.6 5.1-4.6 6.5 0 1.4 4.6 4.2 4.6 6.5 0"
        stroke="var(--nf-color-text-primary)"
        strokeWidth="1.6"
        strokeLinecap="round"
      />
      <circle cx="12" cy="12" r="1.4" fill="var(--accent)" />
    </svg>
  )
}
