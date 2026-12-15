# site/

The Neutrafi website: a Next.js + Fumadocs app with static export.

## Develop

Requires Node.js 22+. Run from this directory.

```sh
npm ci
npm run dev
```

## Check

```sh
npm run typecheck
npm run build
```

`npm run build` writes the static site to `out/`.

## Content

- Documentation pages live in `content/docs/`.
- The landing page lives in `app/(home)/`, with copy and markup in `page.tsx`,
  components in `components/landing/`, and the scoped stylesheet in
  `app/(home)/landing.css`.

## Deploy

Upload the `out/` folder to any static host.

Set `NEXT_PUBLIC_SITE_URL` at build time so Open Graph URLs are absolute:

```sh
NEXT_PUBLIC_SITE_URL=https://example.com npm run build
```

## Fonts

Inter and JetBrains Mono are self-hosted, both under the SIL Open Font License
1.1. Licence texts are in `app/fonts/OFL-Inter.txt` and
`app/fonts/OFL-JetBrainsMono.txt`.

## Landing images

The landing page is designed on the "Web · Landing" page of the FigCraft file in
the private design repository (`design/figcraft/pages/60-web-landing.mjs`). The
product shots in `public/landing/` are exported from its "Web / Landing / Assets"
board at 2×. After changing the app's look, rebuild the design file and export
them again from the repository root:

```sh
node design/figcraft/build.mjs --no-render
for n in window popover phone; do for m in dark light; do
  ~/.dsh/crafts/bin/figcraft-cli export design/Neutrafi.figcraft --page "Web · Landing" \
    --node "Web asset / $n-$m" --scale 2 --format webp --out site/public/landing/$n-$m.webp
done; done
for n in plugin phone-target-dark phone-target-light; do
  ~/.dsh/crafts/bin/figcraft-cli export design/Neutrafi.figcraft --page "Web · Landing" \
    --node "Web asset / $n" --scale 2 --format webp --out site/public/landing/$n.webp
done
```
