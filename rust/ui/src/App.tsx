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
    <div className="min-h-screen bg-background">
      <div className="mx-auto max-w-[1240px] px-6 py-7">
        <Header
          audio={audio}
          enabled={settings.enabled}
          busy={busy}
          onToggleEnabled={eq.setEnabled}
          onToggleAudio={() => void eq.toggleAudio()}
          onApplyLive={() => void eq.applyLive()}
          onReset={() => void eq.resetAll()}
        />

        <main className="mt-5 overflow-hidden rounded-[14px] border bg-card">
          <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_350px]">
            <div className="divide-y">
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
            </div>

            <aside className="flex flex-col divide-y border-t lg:border-l lg:border-t-0">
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
        </main>

        <footer className="flex items-center justify-between gap-4 pt-3 text-[10.5px] text-muted-foreground">
          <span>Local processing only</span>
          <span
            className={`text-right ${toast.tone === 'good' ? 'text-emerald-400' : toast.tone === 'error' ? 'text-destructive' : ''}`}
            data-testid="toast"
            role="status"
          >
            {toast.text}
          </span>
        </footer>
      </div>
    </div>
  )
}
