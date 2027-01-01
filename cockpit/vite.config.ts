import { defineConfig, searchForWorkspaceRoot } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { fileURLToPath } from 'node:url'
import { execFileSync } from 'node:child_process'
import { compressed } from './compress'

// The cockpit (theseus-45n5): the web UI, served by theseusd at / (theseus-vm3n.6; its old /cockpit/ redirects)
// and embedded from crates/theseusd/cockpit/dist. The protocol client is src/protocol.ts, whose types
// (src/protocol.gen) a theseus-protocol test writes from the Rust ones.
//
// `npm run dev` serves the page on 127.0.0.1:5174, and the page connects STRAIGHT to the daemon's /ws
// (THESEUS_DEV_DAEMON; default a scratch daemon on 127.0.0.1:7434, never the owner's 7433). Set that daemon's
// `[web] dev_origin = "http://127.0.0.1:5174"` while developing (off by default; each use is ledgered). There is
// no /ws proxy: a proxy, whether or not it rewrites Origin, relays other pages and other users' processes to the
// daemon from the operator's own socket (theseus-zab, theseus-88im). Never add one.
const devDaemon = process.env.THESEUS_DEV_DAEMON ?? '127.0.0.1:7434'
// The Benchmarks view (theseus-raf4) reads the published runs, `docs/benchmarks/`, which the build embeds: the dev
// server may read that one directory outside the cockpit too, read only.
const benchmarks = fileURLToPath(new URL('../docs/benchmarks', import.meta.url))

// How much of the first ship is still aboard (344): of the lines of the first daemon, those no change has taken out since,
// as git counts lines. Null where git cannot say (no repository, or a shallow one).
const firstShip = (() => {
  try {
    const lines = (range: string[], col: number) => execFileSync('git', ['diff', '--numstat', ...range, '--', '../crates'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'], maxBuffer: 1 << 28 })
      .split('\n').reduce((n, l) => n + (Number(l.split('\t')[col]) || 0), 0)
    const first = '707810602'
    const all = lines(['4b825dc642cb6eb9a060e54bf8d69288fbee4904', first], 0)
    return all ? Math.round((100 * (all - lines([first, 'HEAD'], 1))) / all) : null
  } catch { return null }
})()

export default defineConfig({
  base: '/',
  plugins: [react(), tailwindcss(), compressed()],
  define: {
    'import.meta.env.VITE_THESEUS_DEV_DAEMON': JSON.stringify(devDaemon),
    __FIRST_SHIP__: JSON.stringify(firstShip),
  },
  resolve: {
    alias: {
      '@protocol': fileURLToPath(new URL('./src/protocol.ts', import.meta.url)),
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  build: {
    outDir: '../crates/theseusd/cockpit/dist',
    emptyOutDir: true,
    sourcemap: false,
    chunkSizeWarningLimit: 1500,
  },
  server: {
    host: '127.0.0.1',
    port: 5174,
    strictPort: true,
    fs: { allow: [searchForWorkspaceRoot(process.cwd()), benchmarks] },
  },
})
