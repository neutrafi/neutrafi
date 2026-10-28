# Neutrafi EQ — interface system

**Mode:** Operate. The user is mixing, not browsing; precision and low cognitive
load outrank expression.

**Installed design skill:** `impeccable` 4.8.0 at
`~/.agents/skills/impeccable`. Mechanical detector: no findings on the changed
UI files.

## Surface

One bordered console deck (`rounded-[14px]`, `bg-card`, 1px `border`) contains
all four working areas. Sections are separated by rules, not nested cards. The
only elevation is the dropdown overlay; inputs and panels are border-led.

## Type

- **UI:** IBM Plex Sans Variable (self-hosted). One sans family for headings,
  labels, buttons, and body.
- **Data/code:** IBM Plex Mono, used only for frequency/gain/rate readouts,
  fader scales, and APO source text.
- Scale: 28px product name, 13px section headings, 11–12px body/labels, 9–10px
  metadata. No display face in controls.

## Color

| Token                | Role                                   |
| -------------------- | -------------------------------------- |
| `--background`       | near-black page                        |
| `--card`             | console deck                           |
| `--border`           | quiet separators and control outlines  |
| `--primary`          | the single action color and fader fill |
| `--muted-foreground` | secondary labels and data              |
| `--destructive`      | errors and remove affordances          |
| emerald              | live-session status only               |

One amber accent, one green state color, one red error color. No gradients,
stripes, or decorative glow.

## Components

shadcn/ui primitives: Button, Slider, Switch, Select, Input, Checkbox, Textarea.
They live in `src/components/ui/`. Tailwind tokens are mapped in
`tailwind.config.js`; base variables are in `src/styles.css`; the shadcn registry
config is `components.json`.

## Interaction

- One primary action: **Start system audio**. Apply live is secondary; APO,
  preamp, and add-band actions are outline/ghost.
- Every control has hover, focus-visible, disabled, and error/success feedback
  where applicable.
- Empty parametric state removes the table header instead of showing an empty
  grid.
- Mobile: the console becomes a single column; the ten faders wrap into two
  five-band rows at ≤720px.

## Verification

- `npm run typecheck`, `npm run lint`, `npm run format:check`
- `npm test` (9 component tests)
- `npm run test:e2e` (8 Playwright flows including axe serious/critical)
- `npm run tauri:build -- --no-bundle` and visual check at 1180×820
- Impeccable detector: `[]`
