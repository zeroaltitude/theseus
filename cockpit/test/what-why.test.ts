// A self-improvement card opens with its What and its Why, as the web console draws it: the card component itself,
// rendered to the page's own markup, for the two kinds the daemon asks (a change to publish, and a merge to install).
// The card is JSX, which node cannot read, so vite loads it as it does for the page.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { fileURLToPath } from 'node:url'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { MemoryRouter } from 'react-router'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { createServer, type ViteDevServer } from 'vite'

const src = (p: string) => fileURLToPath(new URL(`../src/${p}`, import.meta.url))
const LINES = 'What: Theseus trims his own sails when the wind turns.\nWhy: You are not woken at night to do it.\n'
  + 'Checked: a second model read the change and says both lines are true of it.'
const NONE = 'What and Why: nobody wrote these two lines for this change, so read what it does below.'

let vite: ViteDevServer
let draw: (c: unknown) => string
before(async () => {
  // The page opens its connection as it loads. Here it reaches nothing, and so tries nothing again.
  globalThis.WebSocket = class { close() {} } as any
  // Only the source is read: no page is served, and nothing is watched or optimized.
  vite = await createServer({
    configFile: false, logLevel: 'error', appType: 'custom', optimizeDeps: { noDiscovery: true },
    server: { middlewareMode: true, ws: false, watch: null },
    resolve: { alias: { '@protocol': src('protocol.ts'), '@': src('.') } },
  })
  const { ConfirmCard } = await vite.ssrLoadModule('/src/components/ConfirmCard.tsx')
  draw = (c) => renderToStaticMarkup(createElement(MemoryRouter, null,
    createElement(QueryClientProvider, { client: new QueryClient() } as any, createElement(ConfirmCard, { c }))))
})
after(() => vite.close())

const ask = (tool: string, what: string, detail: string, input: object) => ({
  correlation_id: 'act_1', session_id: 'ses_1', execution_id: 'exe_1', tool, input, reason: detail, by: 'operator',
  requested_at_ms: 1, expires_at_ms: 0, floor: false,
  plain: { who: 'Theseus', what, why: '', held: '', risk: 'writes', yes: '', no: '', detail },
})

/** The text of the page, a line for each block: what is read, in the order it is read. */
const read = (html: string) => html.replace(/<\/div>/g, '\n').replace(/<[^>]+>/g, '').replace(/&#x27;/g, "'").replace(/\n+/g, '\n')

for (const [name, c, rest] of [
  ['a change to publish', (top: string) => ask('self.contribute.ack', 'merge and install “Trim the sails”', `${top}\n\nYes publishes this change to main AND installs it`, { head: 'abc', branch: 'self/trim' }), 'Yes publishes'],
  ['a merge to install', (top: string) => ask('self.install.ack', 'install 1a2b3c4d', `${top}\n\nInstall the change Theseus joined: Trim the sails, 1a2b3c4d?`, { merge: '1a2b3c4d', branch: 'self/trim' }), 'Install the change'],
] as const) {
  test(`${name} opens with What and Why on the page, each on its own line, before anything else it says`, () => {
    for (const top of [LINES, NONE]) {
      const html = draw(c(top))
      const text = read(html)
      if (top === LINES) console.log(`--- the web console draws\n${text.trim()}\n---`)
      const at = text.indexOf(top)
      assert.ok(at > 0, text)
      assert.ok(at < text.indexOf(rest), text)
      // Above it: the card's one-line heading and its small facts. No code, and no raw arguments, anywhere.
      assert.ok(text.slice(0, at).trim().split('\n').length <= 3, text)
      assert.ok(!html.includes('<pre') && !text.includes('self/trim'), text)
      // The box they are in keeps their line breaks.
      assert.match(html, /<div class="[^"]*whitespace-pre-wrap[^"]*">What/)
    }
  })
}
