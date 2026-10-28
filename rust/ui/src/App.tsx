import { ApoPanel } from './components/ApoPanel'
import { GraphicEq } from './components/GraphicEq'
import { Header } from './components/Header'
import { ParametricPanel } from './components/ParametricPanel'
import { PreampPanel } from './components/PreampPanel'
import { ResponseCurve } from './components/ResponseCurve'
import { useEq } from './hooks/useEq'
import { suggestedPreamp } from './lib/eq'

export default function App() {
  const eq = useEq()
  const { snapshot, audio, toast, busy } = eq
  const { settings } = snapshot
  const suggestion = suggestedPreamp(settings)

  return (
    <div className="app">
      <Header
        audio={audio}
        enabled={settings.enabled}
        busy={busy}
        onToggleEnabled={eq.setEnabled}
        onToggleAudio={() => void eq.toggleAudio()}
        onApplyLive={() => void eq.applyLive()}
        onReset={() => void eq.resetAll()}
      />

      <div className="console-bar">
        <span>OV–1 / Global Equalizer</span>
        <span>
          {snapshot.sampleRate / 1000} kHz <i /> {snapshot.stageCount} stages <i />{' '}
          {snapshot.graphicBandCount} graphic
        </span>
      </div>

      <div className="layout">
        <main className="left">
          <ResponseCurve
            settings={settings}
            response={snapshot.response}
            headroomLabel={`${snapshot.stageCount} stages · ${snapshot.sampleRate / 1000} kHz`}
          />
          <GraphicEq
            settings={settings.graphic}
            enabled={settings.enabled}
            onChange={eq.setGraphicBand}
          />
        </main>

        <aside className="right">
          <PreampPanel
            preampDb={settings.preampDb}
            suggestedDb={snapshot.suggestedPreampDb || suggestion}
            onChange={eq.setPreamp}
            onAuto={() => eq.setPreamp(suggestion)}
          />
          <ParametricPanel
            bands={settings.parametric.bands}
            onChange={eq.setBand}
            onAdd={eq.addBand}
            onRemove={eq.removeBand}
          />
          <ApoPanel onApply={eq.applyApoText} onExport={eq.exportApoText} />
        </aside>
      </div>

      <footer className="footer">
        <span className="footer-rule" aria-hidden="true" />
        <span>Neutrafi EQ · Rust engine · Tauri 2 · React</span>
        <span className={`toast toast-${toast.tone}`} data-testid="toast" role="status">
          {toast.text}
        </span>
      </footer>
    </div>
  )
}
