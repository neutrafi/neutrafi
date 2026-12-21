import { createDemoDraft } from '../survey/draft'
import { createSurveyEngineCore } from '../survey/engine'
import type { SurveyEngine, SurveyEngineOptions, SurveyProviders } from '../survey'
import { buildAnalysis, buildDesign, buildVerification } from './curves'
import { LEVEL_READINGS } from './levels'

/**
 * The survey engine with deterministic mock providers for analysis, design,
 * verification and the demo room. Browser preview and tests use this; the
 * desktop app replaces the providers through `createSurveyEngine`.
 */
export function createMockSurveyEngine(options: SurveyEngineOptions = {}): SurveyEngine {
  const defaults: SurveyProviders = {
    analyze: async (draft) => ({ analysis: buildAnalysis(draft) }),
    design: async (draft, analysis) => buildDesign(draft, analysis),
    verify: async (_draft, design) => ({
      verification: buildVerification('pass', {
        latencyMs: design?.latencyMs ?? null,
        rt60S: null,
      }),
    }),
    demo: async (draft) => {
      const demoDraft = createDemoDraft(draft)
      const analysis = buildAnalysis(demoDraft)
      return { draft: demoDraft, analysis, design: buildDesign(demoDraft, analysis) }
    },
    levelCheck: async () => ({ ...LEVEL_READINGS.good }),
  }
  return createSurveyEngineCore({
    ...options,
    providers: { ...defaults, ...options.providers },
  })
}
