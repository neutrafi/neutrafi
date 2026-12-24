// Inter (text) and Inter Tight (display) serve Windows and Linux; macOS uses
// the system font (SF Pro) first, so these files are never fetched there.
import '@fontsource-variable/inter'
import '@fontsource-variable/inter-tight'
// JetBrains Mono sets the Neutrafi wordmark on every platform.
import '@fontsource-variable/jetbrains-mono'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App'
import { AppearanceProvider, applyStoredAppearance } from './components/AppearanceProvider'
import { UiErrorBoundary } from './components/UiErrorBoundary'
import { refuseStrayFileDrops } from './lib/fileDrops'
import { applyGlass } from './lib/theme'
import { installUiErrorHandlers } from './lib/uiErrors'
import { OsdView } from './osd/OsdView'
import { isPopoverRoute } from './popover/trayApi'
import './styles.css'

applyStoredAppearance()
installUiErrorHandlers()
refuseStrayFileDrops()

// No WebKit "Reload" menu on the app's chrome; keep the context menu where it
// helps: in fields and on selected text. Dev builds keep it for Inspect.
if (import.meta.env.PROD) {
  window.addEventListener('contextmenu', (event) => {
    const field = (event.target as Element | null)?.closest?.(
      'input, textarea, [contenteditable="true"]',
    )
    if (!field && !window.getSelection()?.toString()) event.preventDefault()
  })
}

const root = document.getElementById('root')
if (!root) throw new Error('missing #root element')

// The volume OSD window loads the same bundle with `?view=osd`.
const isOsd = new URLSearchParams(window.location.search).get('view') === 'osd'
applyGlass(document.documentElement, isOsd ? 'osd' : isPopoverRoute() ? 'popover' : 'main')
if (isOsd) {
  // The OSD window is transparent; only the capsule paints.
  document.body.style.minHeight = '0'
  document.body.style.overflow = 'hidden'
}

createRoot(root).render(
  <StrictMode>
    <UiErrorBoundary>
      {isOsd ? (
        <AppearanceProvider>
          <OsdView />
        </AppearanceProvider>
      ) : (
        <App />
      )}
    </UiErrorBoundary>
  </StrictMode>,
)
