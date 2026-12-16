import * as SwitchPrimitives from '@radix-ui/react-switch'
import * as React from 'react'
import { cn } from '@/lib/utils'

const Switch = React.forwardRef<
  React.ElementRef<typeof SwitchPrimitives.Root>,
  React.ComponentPropsWithoutRef<typeof SwitchPrimitives.Root>
>(({ className, ...props }, ref) => (
  <SwitchPrimitives.Root
    className={cn(
      'peer inline-flex h-6 w-[42px] shrink-0 cursor-pointer items-center rounded-full bg-[var(--nf-switch-track-off)] shadow-[var(--nf-inset-recess)] transition-[background,box-shadow] disabled:cursor-not-allowed disabled:opacity-45 data-[state=checked]:bg-[image:var(--nf-accent-fill)] data-[state=checked]:shadow-[0_2px_12px_var(--nf-glow),inset_0_1px_2px_rgba(0,0,0,0.2)]',
      className,
    )}
    {...props}
    ref={ref}
  >
    <SwitchPrimitives.Thumb
      className={cn(
        'pointer-events-none block h-5 w-5 rounded-full bg-[linear-gradient(180deg,#fff,#eee)] shadow-[0_2px_5px_rgba(0,0,0,0.3),0_0_1px_rgba(0,0,0,0.12)] transition-transform data-[state=checked]:translate-x-5 data-[state=checked]:bg-[image:var(--nf-switch-knob-on)] data-[state=unchecked]:translate-x-0.5',
      )}
    />
  </SwitchPrimitives.Root>
))
Switch.displayName = SwitchPrimitives.Root.displayName

export { Switch }
