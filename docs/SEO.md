# SEO for musisearch

Technical SEO, structured data, accessibility, and initial-load performance work for [`https://musisearch.vercel.app/`](https://musisearch.vercel.app/).

There is no way to guarantee search rankings or Gemini / AI Overview recommendations. The goal of these changes is to remove technical obstacles and give search engines clear, accurate, crawlable information about what musisearch does.

## What changed

### Metadata & structured data (`web/index.html`)
- Descriptive `<title>`: `Melody Search — Find Sheet Music by Melody & Notes | musisearch`
- 155-character `<meta name="description">`, `<meta name="robots" content="index, follow">`, `<meta name="theme-color" content="#1a6cff">`, and `<link rel="canonical" href="https://musisearch.vercel.app/">`
- Open Graph (`og:*`) and Twitter (`twitter:*`) social card tags pointing to `https://musisearch.vercel.app/og-image.png`
- Commented placeholder for the Google Search Console `<meta name="google-site-verification" ...>` token
- JSON-LD `@graph` structured data:
  - `WebApplication` (`MusicApplication`, `operatingSystem: "Any"`, free `Offer`, `isAccessibleForFree: true`, `sameAs` GitHub repo)
  - `FAQPage` matching the five visible FAQ items in `web/src/App.tsx` verbatim
- `<noscript>` plain-text fallback describing the tool, data source, and open-source license

### Social preview image (`web/public/og-image.png`)
- 1200×630 PNG (~101 KB) generated from `docs/screenshot.png` with Pillow, styled to match the app's palette and typography. Not loaded during normal page views, so it adds zero bytes to initial page weight.

### Crawl files (`web/public/robots.txt`, `web/public/sitemap.xml`)
- `robots.txt` allows all crawlers and points to `https://musisearch.vercel.app/sitemap.xml`
- `sitemap.xml` lists the canonical single URL `https://musisearch.vercel.app/`
- Verified `web/vercel.json` has no `X-Robots-Tag` or headers blocking indexing.

### Semantics, crawlable copy & accessibility (`web/src/`)
- Added a single `<h1>` (`Find sheet music by melody`) and concise subtitle above the staff editor panel
- Added a visually hidden `<h2>Search results</h2>` above results so result card `<h3>` titles stay in heading order
- Added a visible **About musisearch / How it works / Frequently asked questions** section below the results area, matching the existing visual style and containing the exact FAQ text used in the JSON-LD
- Accessibility fixes in `StaffEditor.tsx` (`role="group"` on the focusable editor container), `NoteInputToolbar.tsx` (`aria-hidden="true"` on hidden `<kbd>` chips and accidental symbols), `PianoKeyboard.tsx` & `FiltersPanel.tsx` (`aria-hidden="true"` on carets), and `styles.css` (`--muted` darkened `#71717a` → `#63636b` for WCAG AA contrast on `#f4f4f5`, example link target height ≥ 24px)

### Performance (`web/src/hooks/usePlayback.ts`)
- Split `tone` out of the initial bundle via dynamic `import('tone')` (matching how `opensheetmusicdisplay` is lazy-loaded in `web/src/lib/osmd.ts`), and prefetch it after mount when the page is idle (1.5 s delay + `requestIdleCallback` with `setTimeout` fallback) as well as on the first passive `pointerdown` / `keydown` event. Once resolved, the module is cached so `Tone.start()` runs synchronously inside the user gesture with no extra network fetch or `await` boundary.
- Production bundle impact:
  - Main JS chunk: `1,519.98 kB` (`629.14 kB` gzip) → `1,290.62 kB` (`571.76 kB` gzip) — **−229 kB raw / −57.4 kB gzip**
  - Lazy Tone.js chunk: `340.77 kB` (`79.33 kB` gzip), prefetched during idle or first interaction
  - Lazy OSMD chunk: unchanged (`1,473.84 kB` / `386.06 kB` gzip)

## Lighthouse before / after

Run locally with `npx lighthouse http://127.0.0.1:4179/` against `vite preview` (headless Chrome, default mobile emulation). The API server is not running in local preview, so the single `ERR_CONNECTION_REFUSED` console error accounts for Best Practices staying at 96.

| Metric / Category | Before | After |
| --- | ---: | ---: |
| **Performance** | 61 | **100** |
| **Accessibility** | 88 | **100** |
| **Best Practices** | 96 | 96 |
| **SEO** | 82 | **100** |
| First Contentful Paint (FCP) | 0.8 s | 0.8 s |
| Largest Contentful Paint (LCP) | 5.0 s | **0.8 s** |
| Total Blocking Time (TBT) | 940 ms | **0 ms** |
| Cumulative Layout Shift (CLS) | 0.024 | 0.019 |
| Speed Index | 0.9 s | 0.8 s |
| Script evaluation (main thread) | 1,078 ms | **131 ms** |
| Total byte weight (initial load) | 618 KiB | **564 KiB** |

Notes on remaining non-blocking Lighthouse items:
- `errors-in-console` (Best Practices 96): expected `net::ERR_CONNECTION_REFUSED` when previewing without the API backend.
- `valid-source-maps` (Best Practices, weight 0): Vite does not emit production source maps by default.
- `label-content-name-mismatch` (Accessibility, weight 0): the Triplet button displays a stylized `3` with `aria-label="Triplet"`; kept as-is so screen readers hear a clear label instead of `"3"`.

## What we chose not to do

- **No SSR/SSG framework migration:** switching Vite SPA to Next.js/Astro or prerendering adds build complexity beyond this task. Google renders JavaScript, and the key copy is now in both `<noscript>` and the rendered DOM.
- **Did not lazy-load VexFlow / Bravura:** the staff editor renders immediately above the fold, so deferring VexFlow would delay core UI interactivity. It remains the main contributor to unused JS on initial load (`~266 KiB` est. savings).
- **No hidden text, keyword stuffing, or fake schema ratings/reviews:** only honest, user-facing content and valid `WebApplication` + `FAQPage` markup.

## Owner checklist (manual steps)

These actions require account access and cannot be automated from the repository:

1. **Google Search Console**
   - Go to [Google Search Console](https://search.google.com/search-console) and add a URL-prefix property for `https://musisearch.vercel.app/`.
   - Choose **HTML tag** verification, copy the token into the commented `<meta name="google-site-verification" ...>` line in `web/index.html`, uncomment it, commit, and redeploy. (Alternative: upload the verification HTML file to `web/public/`.)
   - Click **Verify** in Search Console.
   - Under **Sitemaps**, submit `https://musisearch.vercel.app/sitemap.xml`.
   - Use **URL Inspection** on `https://musisearch.vercel.app/` and click **Request indexing**.
   - Check the **Enhancements / Structured data** and **Core Web Vitals** reports after Google crawls the site.

2. **Bing Webmaster Tools** (also feeds several AI assistants)
   - Go to [Bing Webmaster Tools](https://www.bing.com/webmasters).
   - Import the verified property directly from Google Search Console (fastest) or verify separately.
   - Confirm `https://musisearch.vercel.app/sitemap.xml` is submitted.

3. **Verify live deployment after release**
   - Check `https://musisearch.vercel.app/robots.txt`, `https://musisearch.vercel.app/sitemap.xml`, and `https://musisearch.vercel.app/og-image.png` return HTTP 200.
   - Test `https://musisearch.vercel.app/` in Google's [Rich Results Test](https://search.google.com/test/rich-results) to confirm `WebApplication` and `FAQPage` parse cleanly.
   - Check social card previews (e.g., opengraph.xyz or Slack/Discord paste).

4. **Off-site & longer-term**
   - Keep the live link in the GitHub repo description/About field and `README.md` (already linked).
   - Share naturally where musicians and music-tech people look for tools (e.g., music theory / sheet music / r/musictheory / r/sheetmusic / Show HN), following each community's self-promotion rules.
   - If you later move to a custom domain, add 301 redirects from `musisearch.vercel.app` and update the canonical URL, `og:url`, `og:image`, `twitter:image`, JSON-LD `url`, `robots.txt`, and `sitemap.xml`.

## Realistic expectations

- Even with clean technical SEO, **indexing and ranking take weeks to months**, and new single-page sites with few external links rarely rank immediately for competitive head terms like "melody search".
- **Google AI Overviews / Gemini recommendations** depend on organic crawlability, third-party mentions/links, and overall domain authority — there is no direct submission mechanism.
- Real usefulness and word-of-mouth links (music educators, forums, GitHub stars, blog posts) will move the needle far more than further on-page tweaking.
