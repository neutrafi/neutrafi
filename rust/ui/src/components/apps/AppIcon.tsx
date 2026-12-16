import { useEffect, useState } from 'react'
import { getAppIcon } from '@/lib/appIconsApi'
import { cn } from '@/lib/utils'

interface AppIconProps {
  identifier: string
  name: string
  color: string
  initial: string
  className?: string
}

/** The app's icon over its letter square; the letter stays if none loads. */
export function AppIcon({ identifier, name, color, initial, className }: AppIconProps) {
  const [iconState, setIconState] = useState<{ identifier: string; icon: string | null }>({
    identifier,
    icon: null,
  })
  const [loadedFor, setLoadedFor] = useState<string | null>(null)
  const [failedFor, setFailedFor] = useState<string | null>(null)

  useEffect(() => {
    let active = true
    void getAppIcon(identifier, name).then((value) => {
      if (active && value) setIconState({ identifier, icon: value })
    })
    return () => {
      active = false
    }
  }, [identifier, name])

  const icon = iconState.identifier === identifier ? iconState.icon : null
  const showImage = icon !== null && failedFor !== identifier
  const showLoaded = showImage && loadedFor === identifier

  return (
    <span
      className={cn('nf-app-icon', className)}
      style={showLoaded ? undefined : { backgroundColor: color }}
      data-loaded={showLoaded ? 'true' : undefined}
      aria-hidden="true"
    >
      {showImage && (
        <img
          src={icon}
          alt=""
          className={showLoaded ? undefined : 'opacity-0'}
          onLoad={() => setLoadedFor(identifier)}
          onError={() => setFailedFor(identifier)}
        />
      )}
      {!showLoaded && initial}
    </span>
  )
}
