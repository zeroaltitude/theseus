// A stand-in for the daemon, to look at the pages with (GitHub issue 158): it serves the built web files and answers
// the page's protocol from made-up data, on 127.0.0.1 alone. It holds no model, no tool and no store: a method it does
// not know is refused, and every method it was asked is kept, so a test can say that a page wrote nothing.
import { createHash } from 'node:crypto'
import { createReadStream, existsSync, readFileSync } from 'node:fs'
import { createServer, type Server } from 'node:http'
import { extname, join, normalize } from 'node:path'
import type { Duplex } from 'node:stream'

export type Answers = (method: string, params: Record<string, unknown>) => unknown
export interface StandIn { port: number; asked: Array<{ method: string; params: unknown }>; refused: Set<string>; push: (method: string, params: unknown) => void; drop: () => void; close: () => Promise<void>; answers: Answers }

const TYPES: Record<string, string> = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png', '.webp': 'image/webp', '.woff2': 'font/woff2', '.json': 'application/json', '.ico': 'image/x-icon' }
const REFUSED = Symbol('refused')
export const refuse = (): never => { throw REFUSED }

/** One text frame, unmasked, as a server sends it. */
function frame(text: string): Buffer {
  const body = Buffer.from(text)
  const head = body.length < 126 ? Buffer.from([0x81, body.length]) : body.length < 65536 ? Buffer.from([0x81, 126, body.length >> 8, body.length & 255]) : Buffer.alloc(10)
  if (body.length >= 65536) { head[0] = 0x81; head[1] = 127; head.writeBigUInt64BE(BigInt(body.length), 2) }
  return Buffer.concat([head, body])
}

/** The text frames in what has come so far, and what is left of it. A browser's frames are masked and, here, whole. */
function read(buf: Buffer): { texts: string[]; rest: Buffer; closed: boolean } {
  const texts: string[] = []
  let closed = false
  for (;;) {
    if (buf.length < 6) break
    const op = buf[0] & 15
    let n = buf[1] & 127, at = 2
    if (n === 126) { if (buf.length < 8) break; n = buf.readUInt16BE(2); at = 4 }
    else if (n === 127) { if (buf.length < 14) break; n = Number(buf.readBigUInt64BE(2)); at = 10 }
    if (buf.length < at + 4 + n) break
    const mask = buf.subarray(at, at + 4)
    const body = Buffer.from(buf.subarray(at + 4, at + 4 + n))
    for (let i = 0; i < n; i++) body[i] ^= mask[i & 3]
    if (op === 1) texts.push(body.toString())
    if (op === 8) closed = true
    buf = buf.subarray(at + 4 + n)
  }
  return { texts, rest: buf, closed }
}

/** `extra` is a script of the look's own, added to every page: a choice put to the owner, never part of the build. */
export function standIn(dist: string, answers: Answers, port = 0, extra?: string): Promise<StandIn> {
  const sockets = new Set<Duplex>()
  const out: StandIn = { port: 0, asked: [], refused: new Set(), answers, push: (method, params) => { for (const s of sockets) s.write(frame(JSON.stringify({ jsonrpc: '2.0', method, params }))) }, drop: () => { for (const s of sockets) s.destroy() }, close: async () => {} }
  const server: Server = createServer((req, res) => {
    const path = normalize(decodeURIComponent(new URL(req.url ?? '/', 'http://x').pathname))
    const file = join(dist, path)
    const at = path !== '/' && file.startsWith(dist) && existsSync(file) && extname(file) ? file : join(dist, 'index.html')
    res.setHeader('content-type', TYPES[extname(at)] ?? 'application/octet-stream')
    res.setHeader('content-security-policy', "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; connect-src 'self'")
    if (extra && path === '/look.js') { res.setHeader('content-type', 'text/javascript'); return res.end(extra) }
    if (extra && at.endsWith('index.html')) return res.end(readFileSync(at, 'utf8').replace('</body>', '<script src="/look.js"></script></body>'))
    createReadStream(at).on('error', () => res.writeHead(404).end()).pipe(res)
  })
  server.on('upgrade', (req, socket) => {
    const key = req.headers['sec-websocket-key']
    if (req.url !== '/ws' || !key || req.headers.origin !== `http://${req.headers.host}`) return socket.destroy()
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${createHash('sha1').update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64')}\r\n\r\n`)
    sockets.add(socket)
    socket.on('close', () => sockets.delete(socket)).on('error', () => sockets.delete(socket))
    let held: Buffer = Buffer.alloc(0)
    socket.on('data', async (d: Buffer) => {
      const r = read(Buffer.concat([held, d]))
      held = r.rest
      if (r.closed) return socket.end()
      for (const t of r.texts) {
        const { id, method, params } = JSON.parse(t) as { id: number; method: string; params?: Record<string, unknown> }
        out.asked.push({ method, params })
        let answer: object
        try { answer = { result: await out.answers(method, params ?? {}) } } catch (e) {
          if (e !== REFUSED) throw e
          out.refused.add(method)
          answer = { error: { code: -32601, message: `the stand-in has no ${method}` } }
        }
        socket.write(frame(JSON.stringify({ jsonrpc: '2.0', id, ...answer })))
      }
    })
  })
  return new Promise((ok) => server.listen(port, '127.0.0.1', () => {
    out.port = (server.address() as { port: number }).port
    out.close = () => { out.drop(); server.closeAllConnections(); return new Promise((done) => server.close(() => done())) }
    ok(out)
  }))
}
