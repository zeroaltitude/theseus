// A real browser with no package for it: Chrome (or Chromium), headless, driven over its own DevTools socket with
// node's WebSocket. `CHROME` names another one. Only what the page tests need: open, size, look, press, read.
import { spawn, type ChildProcess } from 'node:child_process'
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const PLACES = [process.env.CHROME, '/usr/bin/google-chrome', '/usr/bin/chromium', '/usr/bin/chromium-browser', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome']
export const chromeAt = (): string | undefined => PLACES.find((p): p is string => !!p && existsSync(p))

export class Browser {
  private child: ChildProcess
  private dir: string
  private ws!: WebSocket
  private n = 0
  private waits = new Map<number, { ok: (v: any) => void; no: (e: Error) => void }>()
  private session = ''
  /** Every address the page asked for, and everything it complained of. */
  requests: string[] = []
  errors: string[] = []
  /** What the page asked through the browser's own box. */
  dialogs: string[] = []

  private constructor(child: ChildProcess, dir: string) { this.child = child; this.dir = dir }

  /** Chrome, ready to drive; a start that fails leaves nothing running. Nor does a test that is killed: the two pipes
   * (fds 3 and 4, DevTools' other door) carry nothing, and Chrome ends itself when the process that holds them does. */
  static async open(): Promise<Browser> {
    const at = chromeAt()
    if (!at) throw new Error('no Chrome on this machine')
    const dir = mkdtempSync(join(tmpdir(), 'theseus-look-'))
    const child = spawn(at, ['--headless=new', '--no-sandbox', '--disable-gpu', '--no-first-run', '--disable-extensions', '--disable-background-networking', '--hide-scrollbars', '--force-color-profile=srgb', '--remote-debugging-port=0', '--remote-debugging-pipe', `--user-data-dir=${dir}`, 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe', 'pipe', 'pipe'] })
    // Its end closes them under us, which is no error of the test's.
    for (const p of [child.stdio[3], child.stdio[4]]) p?.on('error', () => {})
    const b = new Browser(child, dir)
    try { return await b.start(child) } catch (e) { b.kill(); throw e }
  }

  private async start(child: ChildProcess): Promise<Browser> {
    const b = this
    const url = await new Promise<string>((ok, no) => {
      let said = ''
      const t = setTimeout(() => no(new Error(`Chrome did not start: ${said.slice(-400)}`)), 30_000)
      child.stderr!.on('data', (d: Buffer) => { said += d; const m = /ws:\/\/\S+/.exec(said); if (m) { clearTimeout(t); ok(m[0]) } })
    })
    b.ws = new WebSocket(url)
    await new Promise((ok, no) => { b.ws.onopen = ok; b.ws.onerror = () => no(new Error('no word from Chrome')); setTimeout(() => no(new Error('no word from Chrome')), 10_000).unref() })
    b.ws.onclose = () => b.lost('Chrome went away')
    child.once('exit', () => b.lost('Chrome ended'))
    b.ws.onmessage = (e) => b.heard(JSON.parse(String(e.data)))
    const { targetId } = await b.send('Target.createTarget', { url: 'about:blank' })
    b.session = (await b.send('Target.attachToTarget', { targetId, flatten: true })).sessionId
    for (const d of ['Page', 'Runtime', 'Network', 'Log']) await b.send(`${d}.enable`)
    return b
  }

  private heard(m: any) {
    if (m.id) { const w = this.waits.get(m.id); this.waits.delete(m.id); if (m.error) w?.no(new Error(`${m.error.message}`)); else w?.ok(m.result); return }
    // A question the browser asks (`window.confirm`) stops everything until it is answered: yes, and it is remembered.
    if (m.method === 'Page.javascriptDialogOpening') { this.dialogs.push(m.params.message); void this.send('Page.handleJavaScriptDialog', { accept: true }).catch(() => {}) }
    if (m.method === 'Network.requestWillBeSent') this.requests.push(m.params.request.url)
    else if (m.method === 'Network.webSocketCreated') this.requests.push(m.params.url)
    else if (m.method === 'Runtime.exceptionThrown') this.errors.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text)
    else if (m.method === 'Runtime.consoleAPICalled' && m.params.type === 'error') this.errors.push(m.params.args.map((a: any) => a.value ?? a.description).join(' '))
    else if (m.method === 'Log.entryAdded' && m.params.entry.level === 'error') this.errors.push(`${m.params.entry.text} ${m.params.entry.url ?? ''}`)
  }

  /** Nothing waits for a browser that is gone. */
  private lost(why: string) {
    for (const w of this.waits.values()) w.no(new Error(why))
    this.waits.clear()
  }
  private kill() {
    this.child.kill('SIGKILL')
    rmSync(this.dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
  }

  /** One command, answered within half a minute or refused. */
  send(method: string, params: object = {}, ms = 30_000): Promise<any> {
    const id = ++this.n
    this.ws.send(JSON.stringify({ id, method, params, ...(this.session && !method.startsWith('Target.') ? { sessionId: this.session } : {}) }))
    return new Promise((ok, no) => {
      const t = setTimeout(() => { this.waits.delete(id); no(new Error(`Chrome did not answer ${method}`)) }, ms)
      this.waits.set(id, { ok: (v) => { clearTimeout(t); ok(v) }, no: (e) => { clearTimeout(t); no(e) } })
    })
  }

  size = (width: number, height: number, touch = false) => this.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: touch })
  calm = () => this.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] })

  async eval<T>(js: string): Promise<T> {
    const r = await this.send('Runtime.evaluate', { expression: js, awaitPromise: true, returnByValue: true })
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text)
    return r.result.value as T
  }

  /** Go there and wait until `ready` (a selector) is drawn, the fonts are in, and two frames have passed. */
  async go(url: string, ready = '.sf-page'): Promise<void> {
    await this.send('Page.navigate', { url })
    await this.until(`location.href.startsWith(${JSON.stringify(url.split('#')[0])}) && document.readyState === 'complete' && !!document.querySelector(${JSON.stringify(ready)})`)
    await this.settle()
  }
  settle = (ms = 220) => this.eval(`document.fonts.ready.then(() => new Promise((ok) => setTimeout(() => requestAnimationFrame(() => requestAnimationFrame(() => ok(1))), ${ms})))`)

  async until(js: string, ms = 15_000): Promise<void> {
    const end = Date.now() + ms
    for (;;) {
      if (await this.eval<boolean>(`(() => { try { return !!(${js}) } catch { return false } })()`).catch(() => false)) return
      if (Date.now() > end) throw new Error(`it never came true: ${js}`)
      await new Promise((ok) => setTimeout(ok, 50))
    }
  }

  async key(key: string) {
    const text = key.length === 1 ? key : undefined
    await this.send('Input.dispatchKeyEvent', { type: 'keyDown', key, text })
    await this.send('Input.dispatchKeyEvent', { type: 'keyUp', key })
  }
  /** The key that presses a button. */
  async enter() {
    await this.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: '\r' })
    await this.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 })
  }
  async click(selector: string) {
    const at = await this.eval<{ x: number; y: number } | null>(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return null; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 } })()`)
    if (!at) throw new Error(`nothing to click: ${selector}`)
    await this.mouse('mousePressed', at.x, at.y)
    await this.mouse('mouseReleased', at.x, at.y)
  }
  /** A finger, put down, moved through some places and lifted; with none after the first, a tap. */
  async finger(...at: Array<{ x: number; y: number }>) {
    const send = (type: string, p?: { x: number; y: number }) => this.send('Input.dispatchTouchEvent', { type, touchPoints: p ? [p] : [] })
    await send('touchStart', at[0])
    for (const p of at.slice(1)) await send('touchMove', p)
    await send('touchEnd')
  }
  /** The middle of what a selector finds, or another part of its height (0 its top, 1 its foot). */
  at = (selector: string, part = 0.5) => this.eval<{ x: number; y: number }>(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) throw new Error('nothing at ' + ${JSON.stringify(selector)}); const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height * ${part} } })()`)
  mouse = (type: string, x: number, y: number) => this.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1 })

  async picture(file: string) {
    const { data } = await this.send('Page.captureScreenshot', { format: 'png' })
    writeFileSync(file, Buffer.from(data, 'base64'))
  }

  async close() {
    const gone = new Promise((ok) => this.child.once('exit', ok))
    this.session = ''
    void this.send('Browser.close', {}, 3000).catch(() => {})
    await Promise.race([gone, new Promise((ok) => setTimeout(ok, 4000))])
    this.kill()
  }
}
