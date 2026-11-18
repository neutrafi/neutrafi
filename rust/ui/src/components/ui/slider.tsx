import * as SliderPrimitive from '@radix-ui/react-slider'
import * as React from 'react'
import { cn } from '@/lib/utils'

interface SliderProps extends React.ComponentPropsWithoutRef<typeof SliderPrimitive.Root> {
  thumbClassName?: string
  thumbLabel?: string
}

const Slider = React.forwardRef<React.ElementRef<typeof SliderPrimitive.Root>, SliderProps>(
  ({ className, orientation = 'horizontal', thumbClassName, thumbLabel, ...props }, ref) => (
    <SliderPrimitive.Root
      ref={ref}
      orientation={orientation}
      className={cn(
        'relative flex touch-none select-none items-center',
        orientation === 'vertical' ? 'h-full w-6 flex-col' : 'w-full',
        className,
      )}
      {...props}
    >
      <SliderPrimitive.Track
        className={cn(
          'relative grow overflow-hidden rounded-full border border-[var(--nf-color-border-strong)] bg-secondary',
          orientation === 'vertical' ? 'h-full w-1' : 'h-1 w-full',
        )}
      >
        <SliderPrimitive.Range
          className={cn('absolute bg-primary', orientation === 'vertical' ? 'w-full' : 'h-full')}
        />
      </SliderPrimitive.Track>
      <SliderPrimitive.Thumb
        aria-label={thumbLabel}
        className={cn(
          'block h-4 w-4 rounded-full border-2 border-primary bg-card shadow-raised transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-[var(--nf-color-surface-base)] disabled:pointer-events-none disabled:opacity-50',
          thumbClassName,
        )}
      />
    </SliderPrimitive.Root>
  ),
)
Slider.displayName = SliderPrimitive.Root.displayName

export { Slider }
