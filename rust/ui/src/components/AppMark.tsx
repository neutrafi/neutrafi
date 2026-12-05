export function AppMark({ className, size = 18 }: { className?: string; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="var(--accent)"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      className={className}
    >
      <path d="M12 2.5 C6.75 2.5 2.5 6.75 2.5 12 C2.5 17.25 6.75 21.5 12 21.5 C17.25 21.5 21.5 17.25 21.5 12" />
      <path d="M8 9 H10.3 L13.8 6 V18 L10.3 15 H8 Z" />
      <path d="M16 9.7 C17.4 10.7 17.4 13.3 16 14.3" />
    </svg>
  )
}
