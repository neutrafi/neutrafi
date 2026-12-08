# site/

Static landing page for Neutrafi. Two files do all the work: `index.html` and
`styles.css`. There is no build step, no framework and no JavaScript.

## Preview

```sh
python3 -m http.server -d site 8080
```

Then open <http://localhost:8080>. Opening `index.html` directly from the
filesystem also works.

## Deploy

The folder is plain static files, so it deploys to any static host as it is.
Upload the whole `site/` folder and serve `index.html` at the root.

`og:image` in `index.html` is a relative path (`assets/og-image.png`). Once the
site has a domain, change it to an absolute URL, since social scrapers require
one.

## Contents

- `assets/` — logo lockup, mark, favicons, Apple touch icon and the Open Graph
  image, copied from `design/brand/logo/`. See `design/brand/README.md` for the
  brand rules.
- `fonts/` — self-hosted Inter and JetBrains Mono (Latin, variable weight),
  both under the SIL Open Font License 1.1. Licence texts are in
  `fonts/OFL-Inter.txt` and `fonts/OFL-JetBrainsMono.txt`.
