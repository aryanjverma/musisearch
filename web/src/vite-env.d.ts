/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** Base URL of the musisearch API server, without a trailing slash. Default: http://localhost:8080 */
  readonly VITE_API_BASE?: string
  /** "1" or "true" to use built-in fixture data instead of the server. Dev server only; ignored by `vite build`. */
  readonly VITE_MOCK?: string
}

interface ImportMeta {
  readonly env: ImportMetaEnv
}
