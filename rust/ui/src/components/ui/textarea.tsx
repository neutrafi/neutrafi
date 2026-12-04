import * as React from 'react'
import { cn } from '@/lib/utils'

const Textarea = React.forwardRef<HTMLTextAreaElement, React.ComponentProps<'textarea'>>(
  ({ className, ...props }, ref) => (
    <textarea
      className={cn(
        'flex min-h-[80px] w-full rounded-field border border-input bg-[var(--nf-color-surface-sunken)] px-3 py-2 text-[12px] leading-relaxed placeholder:text-[var(--nf-color-text-tertiary)] focus-visible:border-[var(--nf-color-focus-ring)] disabled:cursor-not-allowed disabled:opacity-50',
        className,
      )}
      ref={ref}
      {...props}
    />
  ),
)
Textarea.displayName = 'Textarea'

export { Textarea }
