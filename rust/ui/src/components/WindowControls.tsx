import { getCurrentWindow } from '@tauri-apps/api/window'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useOptionalAppearance } from '@/components/AppearanceProvider'
import { call, isTauri, subscribe } from '@/lib/api'
import {
  headerInsets,
  previewChromeState,
  resolveFrameTarget,
  type WindowButtonId,
  type WindowChromeFrame,
  type WindowChromeState,
} from '@/lib/windowChrome'
import { getWindowChromeState, subscribeWindowChrome } from '@/lib/windowChromeApi'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'

function labelFor(kind: WindowButtonId, maximized: boolean): string {
  if (kind === 'maximize') return maximized ? 'Restore' : 'Maximize'
  return kind === 'minimize' ? 'Minimize' : 'Close'
}

/** Hover text: Close hides to the tray, it does not quit. */
function titleFor(kind: WindowButtonId, maximized: boolean): string {
  if (kind === 'close') return 'Close keeps Neutrafi running in the tray'
  return labelFor(kind, maximized)
}

function Glyph({ kind, maximized }: { kind: WindowButtonId; maximized: boolean }) {
  return (
    <svg
      width="10"
      height="10"
      viewBox="0 0 10 10"
      fill="none"
      stroke="currentColor"
      strokeWidth="1"
      shapeRendering="crispEdges"
      aria-hidden="true"
      focusable="false"
    >
      {kind === 'minimize' && <path d="M0 5H10" />}
      {kind === 'maximize' &&
        (maximized ? (
          <path d="M2.5 0.5H9.5V7.5M0.5 2.5H7.5V9.5H0.5Z" />
        ) : (
          <rect x="0.5" y="0.5" width="9" height="9" />
        ))}
      {kind === 'close' && <path d="M0.5 0.5L9.5 9.5M0.5 9.5L9.5 0.5" />}
    </svg>
  )
}

function currentFrame(): WindowChromeFrame | null {
  if (typeof document === 'undefined') return null
  const root = document.documentElement
  return resolveFrameTarget(
    isTauri,
    root.dataset.os,
    root.dataset.view,
    typeof window === 'undefined' ? '' : window.location.search,
  )
}

/**
 * The main window's own minimise, maximise and close buttons on Windows and
 * Linux. Rendered once outside AppShell, fixed above dialogs for the main
 * window only. In the browser preview it appears only with `?frame=win|linux`
 * and its buttons do nothing.
 */
export function WindowControls() {
  const appearance = useOptionalAppearance()
  const frame = currentFrame()
  const preview =
    typeof window === 'undefined'
      ? null
      : previewChromeState(
          window.location.search,
          appearance
            ? { title_bar: appearance.windowTitleBar, buttons: appearance.windowButtons }
            : undefined,
        )
  const [tauriChrome, setTauriChrome] = useState<WindowChromeState | null>(null)
  const [maximized, setMaximized] = useState(false)
  const [focused, setFocused] = useState(true)
  const [snapState, setSnapState] = useState<'idle' | 'hover' | 'pressed'>('idle')
  const maximizeRef = useRef<HTMLButtonElement | null>(null)
  const [trayNoticeOpen, setTrayNoticeOpen] = useState(false)
  const chrome = isTauri ? tauriChrome : preview
  const snapActive =
    isTauri &&
    frame === 'win' &&
    chrome?.title_bar === 'neutrafi' &&
    (chrome.left.includes('maximize') || chrome.right.includes('maximize'))

  useEffect(() => {
    if (!frame || !isTauri) return
    let disposed = false
    const cleanups: Array<() => void> = []
    const windowApi = getCurrentWindow()
    const register = (off: () => void) => {
      if (disposed) off()
      else cleanups.push(off)
    }
    void (async () => {
      try {
        const [initialChrome, initialMaximized, initialFocused] = await Promise.all([
          getWindowChromeState(),
          windowApi.isMaximized(),
          windowApi.isFocused(),
        ])
        if (disposed) return
        setTauriChrome(initialChrome)
        setMaximized(initialMaximized)
        setFocused(initialFocused)
        register(
          await windowApi.onResized(() => {
            void windowApi
              .isMaximized()
              .then((next) => {
                if (!disposed) setMaximized(next)
              })
              .catch(() => {})
          }),
        )
        register(
          await windowApi.onFocusChanged(({ payload }) => {
            if (!disposed) setFocused(Boolean(payload))
          }),
        )
        register(
          await subscribeWindowChrome((next) => {
            if (!disposed) setTauriChrome(next)
          }),
        )
      } catch {
        // Without a window bridge the controls stay hidden.
      }
    })()
    return () => {
      disposed = true
      cleanups.forEach((off) => off())
    }
  }, [frame])

  // The Windows 11 snap picker is a native child window over the maximize
  // button. Keep it on the button's CSS-pixel rectangle, and remove it when
  // the button is hidden or the system title bar is in use.
  useLayoutEffect(() => {
    if (!isTauri || frame !== 'win') return
    if (!snapActive) {
      void call('snap_picker_set_rect', { rect: null }).catch(() => {})
      return
    }
    let disposed = false
    let last = ''
    const update = () => {
      if (disposed) return
      const button = maximizeRef.current
      if (!button || !button.isConnected) return
      const box = button.getBoundingClientRect()
      const rect = { x: box.left, y: box.top, width: box.width, height: box.height }
      const key = `${rect.x},${rect.y},${rect.width},${rect.height}`
      if (key === last) return
      last = key
      void call('snap_picker_set_rect', { rect }).catch(() => {})
    }
    update()
    let observer: ResizeObserver | null = null
    if (typeof ResizeObserver !== 'undefined') {
      observer = new ResizeObserver(update)
      if (maximizeRef.current) observer.observe(maximizeRef.current)
      observer.observe(document.documentElement)
      observer.observe(document.body)
    }
    const onResize = () => update()
    window.addEventListener('resize', onResize)
    const frameId = requestAnimationFrame(update)
    return () => {
      disposed = true
      cancelAnimationFrame(frameId)
      window.removeEventListener('resize', onResize)
      observer?.disconnect()
      void call('snap_picker_set_rect', { rect: null }).catch(() => {})
    }
  }, [frame, snapActive, chrome])

  // Close hides the window in the desktop, which asks for this notice the
  // first time. Answering it is what the desktop waits for.
  useEffect(() => {
    if (!isTauri) return
    let disposed = false
    let unlisten: (() => void) | null = null
    void subscribe<null>('window://close-notice', () => {
      if (disposed) return
      void call('tray_close_notice_seen').catch(() => {})
      setTrayNoticeOpen(true)
    })
      .then((off) => {
        if (disposed) off()
        else unlisten = off
      })
      .catch(() => {})
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [])

  useEffect(() => {
    if (!snapActive) return
    let disposed = false
    let unlisten: (() => void) | null = null
    void subscribe<string>('window://snap-state', (payload) => {
      if (disposed) return
      setSnapState(payload === 'hover' || payload === 'pressed' ? payload : 'idle')
    })
      .then((off) => {
        if (disposed) {
          off()
          return
        }
        unlisten = off
        setSnapState('idle')
      })
      .catch(() => {})
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [snapActive])

  useLayoutEffect(() => {
    const root = document.documentElement
    if (!frame || !chrome) return
    if (frame === 'mac') {
      const insets = headerInsets(frame, chrome.left, chrome.right)
      root.style.setProperty('--nf-titlebar-inset-left', `${insets.left}px`)
      root.style.setProperty('--nf-titlebar-inset-right', `${insets.right}px`)
      return () => {
        root.style.removeProperty('--nf-titlebar-inset-left')
        root.style.removeProperty('--nf-titlebar-inset-right')
      }
    }
    if (chrome.title_bar !== 'neutrafi') return
    root.dataset.frame = frame
    root.dataset.windowFocused = focused ? 'true' : 'false'
    root.dataset.windowMaximized = maximized ? 'true' : 'false'
    const insets = headerInsets(frame, chrome.left, chrome.right)
    root.style.setProperty('--nf-titlebar-inset-left', `${insets.left}px`)
    root.style.setProperty('--nf-titlebar-inset-right', `${insets.right}px`)
    return () => {
      delete root.dataset.frame
      delete root.dataset.windowFocused
      delete root.dataset.windowMaximized
      root.style.removeProperty('--nf-titlebar-inset-left')
      root.style.removeProperty('--nf-titlebar-inset-right')
    }
  }, [frame, chrome, maximized, focused])

  const acceptTrayNotice = () => {
    setTrayNoticeOpen(false)
    void call('tray_close_notice_accept').catch(() => {})
  }

  // macOS calls the tray the menu bar.
  const place = frame === 'mac' ? 'menu bar' : 'tray'
  const trayNotice = trayNoticeOpen ? (
    <AccessibleDialog
      title={`Neutrafi keeps running in the ${place}`}
      description={`Closing the window hides Neutrafi to the ${place}.`}
      onClose={() => setTrayNoticeOpen(false)}
      testId="tray-notice"
      widthClass="max-w-[440px]"
      closeLabel="Close tray notice"
      footer={
        <>
          <Button variant="secondary" onClick={() => setTrayNoticeOpen(false)}>
            Cancel
          </Button>
          <Button onClick={acceptTrayNotice}>Hide to {place}</Button>
        </>
      }
    >
      <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        Open it again or quit it from the Neutrafi icon in the {place}.
      </p>
    </AccessibleDialog>
  ) : null

  if (!frame || !chrome || frame === 'mac' || chrome.title_bar !== 'neutrafi') return trayNotice
  if (chrome.left.length === 0 && chrome.right.length === 0) return trayNotice

  const act = (kind: WindowButtonId) => {
    if (!isTauri) return
    const windowApi = getCurrentWindow()
    if (kind === 'minimize') {
      void windowApi.minimize()
      return
    }
    if (kind === 'maximize') {
      void windowApi
        .toggleMaximize()
        .then(() =>
          windowApi.isMaximized().then(
            (next) => setMaximized(next),
            () => {},
          ),
        )
        .catch(() => {})
      return
    }
    // Close hides to the tray (tray/popover.rs), which explains it the first time.
    void windowApi.close()
  }

  const renderSide = (side: 'left' | 'right', buttons: WindowButtonId[]) => (
    <div className="nf-window-control-group" data-side={side}>
      {buttons.map((kind) => {
        const label = labelFor(kind, maximized)
        return (
          <button
            key={kind}
            ref={kind === 'maximize' ? maximizeRef : undefined}
            type="button"
            className="nf-window-control"
            data-window-control={kind}
            data-snap={kind === 'maximize' && snapActive ? snapState : undefined}
            aria-label={label}
            title={titleFor(kind, maximized)}
            tabIndex={-1}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => act(kind)}
          >
            <Glyph kind={kind} maximized={maximized} />
          </button>
        )
      })}
    </div>
  )

  return (
    <>
      <div
        className="nf-window-controls"
        data-frame={frame}
        data-window-focused={focused ? 'true' : 'false'}
        data-window-maximized={maximized ? 'true' : 'false'}
      >
        {chrome.left.length > 0 && renderSide('left', chrome.left)}
        {chrome.right.length > 0 && renderSide('right', chrome.right)}
      </div>
      {trayNotice}
    </>
  )
}
