# Neutrafi EQ frontend

React 19 + TypeScript + Vite frontend for the Tauri global EQ.

```sh
npm install
npm run dev            # Vite on http://localhost:5173
npm run build          # dist/ consumed by Tauri
npm run typecheck
npm run lint
npm test
```

`npm run tauri:dev` / `npm run tauri:build` drive the Tauri app in
`../apps/desktop`. In a plain browser the app uses a mock backend; APO import
is desktop-only.

The response canvas, graphic sliders, parametric editor, preamp, APO panel and
live system-audio controls are React components under `src/`.
