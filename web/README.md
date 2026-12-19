# musisearch web

React + TypeScript + Vite frontend for musisearch. See `../docs/DESIGN.md` (§4 API, §5 web).

```sh
npm install
npm run dev        # http://localhost:5173, talks to VITE_API_BASE (default http://localhost:8080)
npm run dev:mock   # same, with built-in fixture data (VITE_MOCK=1), no backend needed
npm test           # vitest
npm run build      # tsc + vite build
npm run lint       # oxlint
```

Layout: `src/api` (types, client, mock), `src/state` (query reducer with undo/redo), `src/lib` (music math, keymap,
MusicXML generation, OSMD helpers), `src/hooks` (Tone.js playback, in-view), `src/components/{query,results}`.
