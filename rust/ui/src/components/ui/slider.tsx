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
          'relative grow overflow-hidden rounded-full bg-[var(--nf-glass-track)] shadow-[var(--nf-inset-recess)]',
          orientation === 'vertical' ? 'h-full w-1.5' : 'h-1.5 w-full',
        )}
      >
        <SliderPrimitive.Range
          className={cn(
            'absolute rounded-full shadow-[0_0_8px_var(--nf-glow)]',
            orientation === 'vertical'
              ? 'w-full bg-[linear-gradient(0deg,var(--accent-2),var(--accent))]'
              : 'h-full bg-[linear-gradient(90deg,var(--accent-2),var(--accent))]',
          )}
        />
      </SliderPrimitive.Track>
      <SliderPrimitive.Thumb
        aria-label={thumbLabel}
        className={cn(
          'block h-[18px] w-[18px] rounded-full bg-[linear-gradient(180deg,#fff,#eceef3)] shadow-[0_2px_5px_rgba(0,0,0,0.3),0_0_0_1px_rgba(0,0,0,0.12)] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-[var(--nf-color-surface-base)] disabled:pointer-events-none disabled:opacity-50',
          thumbClassName,
        )}
      />
    </SliderPrimitive.Root>
  ),
)
Slider.displayName = SliderPrimitive.Root.displayName

export { Slider }
