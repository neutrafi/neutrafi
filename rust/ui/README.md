# Neutrafi frontend

React 19 + TypeScript + Vite frontend for the Tauri global EQ, styled with
**Tailwind CSS** and **shadcn/ui** primitives (Button, Slider, Switch, Select,
Input, Checkbox, Textarea). Inter, Inter Tight and JetBrains Mono are self-hosted.

```sh
npm install
npm run dev            # Vite on http://localhost:5173
npm run build          # dist/ consumed by Tauri
npm run typecheck
npm run lint
npm test
npx playwright install chromium   # once
npm run test:e2e
```

The Playwright suite runs the browser build against the mock backend; the mock
accepts a small APO subset so import/export and error paths are exercised. Real
audio/APO behavior is covered by the Rust tests and the Tauri production build.
The suite includes an axe serious/critical accessibility gate.
`rust/scripts/test-all.sh` runs the combined Rust + frontend + E2E + Tauri gate.

`npm run tauri:dev` / `npm run tauri:build` drive the Tauri app in
`../apps/desktop`. In a plain browser the app uses a mock backend; APO import
is desktop-only.

The response canvas, graphic sliders, parametric editor, preamp, APO panel and
live system-audio controls are React components under `src/`. Shared Tailwind
tokens live in `src/styles.css`; `components.json` is the shadcn registry config.
The UI is one surface with section dividers — no nested card grid.
