# musisearch web

React + TypeScript + Vite frontend for musisearch. See `../docs/DESIGN.md` (§4 API, §5 web).

```sh
npm install
npm run dev        # http://localhost:5173, talks to VITE_API_BASE (default http://localhost:8080)
npm run dev:mock   # same, with built-in fixture data (VITE_MOCK=1), no backend needed (dev server only)
npm test           # vitest
npm run build      # tsc + vite build
npm run lint       # oxlint
```

Layout: `src/api` (types, client, mock), `src/state` (query reducer with undo/redo), `src/lib` (music math, keymap,
MusicXML generation, OSMD helpers), `src/hooks` (Tone.js playback, in-view), `src/components/{query,results}`.

## Configuration

`VITE_*` variables are inlined at build time (see `.env.example`, typed in `src/vite-env.d.ts`):

| Variable | Default | Purpose |
| --- | --- | --- |
| `VITE_API_BASE` | `http://localhost:8080` | API server URL, no trailing slash |
| `VITE_MOCK` | unset | `1` = fixture data instead of the server; ignored by `npm run build` |

## Deploying (Vercel or Cloudflare Pages)

The build is a static site in `dist/`, served from the site root; the API is hosted separately.

- **Vercel:** `vercel.json` sets the build and the same headers as `_headers`. Import the repo with Root Directory
  `web`, or run `npx vercel --prod` from this folder. Step-by-step: [`docs/DEPLOY.md`](../docs/DEPLOY.md#4-web-app-on-vercel-recommended).
- **Cloudflare Pages:** the settings below.

- Root directory `web`, build command `npm run build`, output directory `dist`.
- Set `VITE_API_BASE` (e.g. `https://api.example.com`) in the Pages project's variables for Production and Preview,
  or locally in `.env.production.local` (see `.env.production.example`). The build warns if it's unset.
- The API must allow the site's origin via CORS.
- `public/_headers` is copied to `dist/`: long-lived immutable caching for hashed `/assets/*`, `no-cache` for
  `index.html`, and basic security headers. The app has no client-side routes, so no SPA redirect is needed.

