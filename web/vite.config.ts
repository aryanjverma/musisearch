/// <reference types="vitest/config" />
import react from '@vitejs/plugin-react'
import { defineConfig, loadEnv } from 'vite'

export default defineConfig(({ command, mode }) => {
  if (command === 'build') {
    // loadEnv also picks up VITE_* variables from the process environment (e.g. Cloudflare Pages settings).
    const env = loadEnv(mode, process.cwd(), 'VITE_')
    if (!env.VITE_API_BASE)
      console.warn(
        '\n[musisearch] VITE_API_BASE is not set: this build will call http://localhost:8080. ' +
          'Set it to the public API URL for deployment (see .env.production.example).\n',
      )
  }
  return {
    plugins: [react()],
    // Served from the site root (Cloudflare Pages); index.html references /assets/*.
    base: '/',
    server: { port: 5173, strictPort: true },
    preview: { port: 5173 },
    // OSMD (~1.5 MB) is its own lazily loaded chunk.
    build: { chunkSizeWarningLimit: 1600 },
    test: {
      environment: 'node',
      include: ['src/**/*.test.ts'],
    },
  }
})
