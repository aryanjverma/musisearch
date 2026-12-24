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
MusicXML generation, OSMD helpers), `src/hooks` (Tone.js playback, humming recorder, in-view), `src/components/{query,results}`.

## Configuration

`VITE_*` variables are inlined at build time (see `.env.example`, typed in `src/vite-env.d.ts`):

| Variable | Default | Purpose |
| --- | --- | --- |
| `VITE_API_BASE` | `http://localhost:8080` | API server URL, no trailing slash |
| `VITE_MOCK` | unset | `1` = fixture data instead of the server; ignored by `npm run build` |

## Deploying

The build is a static site in `dist/`; the API is hosted separately. `vercel.json` sets the build, caching and
security headers. Import the repo on Vercel with Root Directory `web` and set `VITE_API_BASE` to the API URL, or run
`npx vercel --prod` from this folder. The API must allow the site's origin via CORS. Step by step:
[`docs/DEPLOY.md`](../docs/DEPLOY.md#4-web-app-on-vercel).
