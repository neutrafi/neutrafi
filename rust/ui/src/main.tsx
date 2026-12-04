import '@fontsource-variable/ibm-plex-sans'
import '@fontsource/ibm-plex-mono/latin-400.css'
import '@fontsource/ibm-plex-mono/latin-500.css'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App'
import { applyStoredAppearance } from './components/AppearanceProvider'
import { OsdView } from './osd/OsdView'
import './styles.css'

applyStoredAppearance()

const root = document.getElementById('root')
if (!root) throw new Error('missing #root element')

// The volume OSD window loads the same bundle with `?view=osd`.
const isOsd = new URLSearchParams(window.location.search).get('view') === 'osd'
if (isOsd) {
  // The OSD window is transparent; only the pill paints.
  document.documentElement.style.background = 'transparent'
  document.body.style.background = 'transparent'
  document.body.style.minHeight = '0'
  document.body.style.overflow = 'hidden'
}

createRoot(root).render(<StrictMode>{isOsd ? <OsdView /> : <App />}</StrictMode>)
