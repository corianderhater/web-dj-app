import { svelte } from '@sveltejs/vite-plugin-svelte'
import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vite'

const at = (path: string) => fileURLToPath(new URL(path, import.meta.url))

/** `--mode web` builds the browser version, where src/web takes the place of Tauri. */
export default defineConfig(({ mode }) => ({
  plugins: [svelte()],
  ...(mode === 'web' && {
    base: './',
    resolve: { alias: { '@tauri-apps/api/core': at('./src/web/core.ts'), '@tauri-apps/api/window': at('./src/web/window.ts') } },
    worker: { format: 'es' as const },
  }),
  clearScreen: false,
  server: { port: 5183, strictPort: true, host: '127.0.0.1' },
  build: { target: 'es2022', assetsInlineLimit: 0, outDir: mode === 'web' ? 'dist-web' : 'dist' },
}))
