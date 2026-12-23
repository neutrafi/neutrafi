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

After you change the app's look, take the pictures again.

1. `public/landing/plugin.webp` comes from a plugin test that writes a PNG file
   to the temporary folder. Run the test in `rust/`, then convert the file:

   ```sh
   cargo test -p nf-plugin render_headless_screenshot -- --ignored --nocapture
   ffmpeg -i nf-plugin-editor-site.png -quality 88 plugin.webp
   ```

2. In `rust/ui`, run `npm run clips -- landing`. It takes the window and popover
   pictures in `public/landing/` at 2×, then makes `public/og-image.png` and the
   two banners in `../docs/assets/` from all pictures.

The phone pictures are exported from the landing design.

## Guide clips

`npm run clips -- <name>` in `rust/ui` films the real interface into
`public/docs/clips/`, one picture at a time, so a slow computer makes the same
smooth clip. Without a name it films all of them, and `--workers=4` films four
at once.

GitHub does not play video files in a README, so four clips are also animated
pictures. After you film one of them again, convert it in `public/docs/clips/`:

```sh
for clip in calibrate-measure eq-graphic phone-pair tray-tabs; do
  ffmpeg -y -i $clip.mp4 -vf fps=20,scale=800:-1:flags=lanczos \
    -c:v libwebp_anim -q:v 65 -compression_level 6 -loop 0 ../../../../docs/assets/$clip.webp
done
```
