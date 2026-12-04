import * as React from 'react'
import { cn } from '@/lib/utils'

const Input = React.forwardRef<HTMLInputElement, React.ComponentProps<'input'>>(
  ({ className, type, ...props }, ref) => (
    <input
      type={type}
      className={cn(
        'flex h-8 w-full rounded-field border border-input bg-[var(--nf-color-surface-sunken)] px-3 py-1 text-[13px] text-foreground transition-colors placeholder:text-[var(--nf-color-text-tertiary)] focus-visible:border-[var(--nf-color-focus-ring)] disabled:cursor-not-allowed disabled:opacity-50',
        className,
      )}
      ref={ref}
      {...props}
    />
  ),
)
Input.displayName = 'Input'

export { Input }
