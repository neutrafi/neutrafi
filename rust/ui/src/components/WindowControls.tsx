import { getCurrentWindow } from '@tauri-apps/api/window'
import { useEffect, useLayoutEffect, useState } from 'react'
import { useOptionalAppearance } from '@/components/AppearanceProvider'
import { isTauri } from '@/lib/api'
import {
  headerInsets,
  previewChromeState,
  resolveFrameTarget,
  type WindowButtonId,
  type WindowChromeFrame,
  type WindowChromeState,
} from '@/lib/windowChrome'
import { getWindowChromeState, subscribeWindowChrome } from '@/lib/windowChromeApi'

function labelFor(kind: WindowButtonId, maximized: boolean): string {
  if (kind === 'maximize') return maximized ? 'Restore' : 'Maximize'
  return kind === 'minimize' ? 'Minimize' : 'Close'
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
  const chrome = isTauri ? tauriChrome : preview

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

  if (!frame || !chrome || frame === 'mac' || chrome.title_bar !== 'neutrafi') return null
  if (chrome.left.length === 0 && chrome.right.length === 0) return null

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
    // A close request: tray/mod.rs decides to hide the main window to the tray.
    void windowApi.close()
  }

  const renderSide = (side: 'left' | 'right', buttons: WindowButtonId[]) => (
    <div className="nf-window-control-group" data-side={side}>
      {buttons.map((kind) => {
        const label = labelFor(kind, maximized)
        return (
          <button
            key={kind}
            type="button"
            className="nf-window-control"
            data-window-control={kind}
            aria-label={label}
            title={label}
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
    <div
      className="nf-window-controls"
      data-frame={frame}
      data-window-focused={focused ? 'true' : 'false'}
      data-window-maximized={maximized ? 'true' : 'false'}
    >
      {chrome.left.length > 0 && renderSide('left', chrome.left)}
      {chrome.right.length > 0 && renderSide('right', chrome.right)}
    </div>
  )
}
