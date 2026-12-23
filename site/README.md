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

In the guide, everything but the control goes dark and a numbered label points at
it. Four clips are also in the project's README, where they look like a short
film with large words. `README_TITLES` in `rust/ui/clips/looks.ts` names them,
and `--project=readme` films only these, into `rust/ui/test-results/readme/`.
GitHub does not play video files in a README, so convert them to animated
pictures in that folder. `img2webp` comes with libwebp. `-kmax` draws the whole
picture again every two seconds; without it, faded words stay visible.

```sh
for clip in calibrate-measure eq-graphic phone-pair tray-tabs; do
  mkdir -p $clip
  ffmpeg -i $clip.mp4 -vf fps=20,scale=720:-1:flags=lanczos $clip/%04d.png
  img2webp -loop 0 -kmin 20 -kmax 40 -lossy -q 60 -m 6 -d 50 $clip/*.png \
    -o ../../../../docs/assets/$clip.webp
done
```
