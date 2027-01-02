// The last "sessions" (issue 340, slice 6). A person talks with Theseus in a place, gives him a task, and reads a transcript or
// a conversation; "session" is a name of the store's. This reads what the interfaces say, the web UI, the terminal and its
// help, Discord, and what the daemon answers, and fails on a new one. What names a thing stays: an id, a flag, a command he
// types (`theseus sessions`), a field. So does a word that stands alone, which is a key and no sentence, except in JSX.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync, statSync } from 'node:fs'
import ts from 'typescript'

const ROOT = new URL('../..', import.meta.url).pathname

/** Where one may stay, by file and a piece of its text, and why. */
const ALLOWED: ReadonlyArray<[file: string, text: string, why: string]> = [
  ...[
    'lib/explainers.ts|Filter by kind, session or text', 'lib/explainers.ts|its session, its kind and a preview', 'views/Ledger.tsx|',
  ].map((x): [string, string, string] => [`cockpit/src/${x.split('|')[0]}`, x.split('|')[1], 'the Ledger shows the store’s own rows, by their own ids']),
  ['cockpit/src/lib/explainers.ts', 'uptime; sessions and turns', 'Systems is for whoever looks into the daemon'],
  ['cockpit/src/views/Systems.tsx', 'sessions · turns', 'Systems is for whoever looks into the daemon'],
  ['cockpit/src/components/SystemsCards.tsx', 'an AWS session', 'AWS’s own word'],
  ['cockpit/src/ops/parity.ts', '', 'the table of what the old pages showed: no page draws it'],
  ['cockpit/src/ship/motion.ts', '', 'the table of what moves on the Ship and why: no page draws it'],
  ['cockpit/src/ship/shaders.ts', '', 'a program for the graphics card, with its comments'],
  ['cockpit/src/lib/world.ts', '', 'the time machine’s check against the daemon, for a builder’s console'],
  ['crates/theseus/src/render.rs', 'ms{} · session {}', 'the last line of `theseus ask`: scripts and the benches read the id after it'],
  ['crates/theseus/src/harness/', 'session files', 'Claude Code’s and Codex’s files are called so'],
  ['crates/theseus/src/import.rs', 'session file', 'Claude Code’s and Codex’s files are called so'],
  ['crates/theseus/src/import.rs', 'OpenClaw session', 'OpenClaw’s own word'],
  ['crates/theseus/src/import.rs', 'OpenClaw\'s own session stores', 'OpenClaw’s own word'],
  ['crates/theseus/src/import_sync.rs', 'openclaw-store session', 'OpenClaw’s own word'],
  ['crates/theseus-protocol/src/cred.rs', 'AWS sessions', 'AWS’s own word'],
  ['crates/theseusd/src/init/service.rs', 'login session', 'systemd’s own word'],
  ['crates/theseusd/src/mcp.rs', '', 'a program reads it, no person'],
  ['crates/theseus-core/src/config/aws.rs', 'role session', 'AWS’s own word'],
  ['crates/theseus-core/src/config/memory.rs', 'or "session"', 'the value he writes in the settings'],
  ['crates/theseus-core/src/rpc/', 'vault session', '1Password’s own word'],
  ['crates/theseus-core/src/rpc/', 'AWS session', 'AWS’s own word'],
  ['crates/theseus-core/src/rpc/task_start.rs', 'a background task the owner started', 'the model reads it: changing it costs the cache'],
  ...['methods.rs|Session {} opened', 'fork.rs|Session {} forked', 'mcp.rs|opened session {}'].map((x): [string, string, string] =>
    [`crates/theseus-core/src/rpc/${x.split('|')[0]}`, x.split('|')[1], 'a row of the Ledger']),
  ['crates/theseus-discord/src/runtime/succession.rs', 'a fresh session starts with your next message. {how}', 'the owner’s locked golden (dm_flow.txt) holds these words'],
  ['crates/theseus-discord/src/runtime/refold.rs', '', 'a line of the log'],
]

/** What of the daemon's core a person reads: its answers, its notices, and what it says of his settings. */
const CORE = ['rpc/', 'config/', 'needs_you/', 'defcon/words.rs', 'voice.rs', 'succession.rs', 'turn/overage.rs', 'import/sync_run.rs', 'judge/people/backfill.rs', 'judge/people/sweep.rs']
const RUST = ['theseus/src/', 'theseusd/src/', 'theseus-tui/src/', 'theseus-discord/src/', 'theseus-protocol/src/', ...CORE.map((f) => `theseus-core/src/${f}`)].map((f) => `crates/${f}`)

const WORD = /(?<![\w.\-/:?&=#<{`'|[])[Ss]essions?(?!\w|[-_/=}|\]]|:(?:\S|$)|\.\w)/
/** The command itself, as he types it. */
const TYPED = /\b(?:theseus )?sessions (?=--)|\btheseus sessions\b/g

const walk = (at: string): string[] => (statSync(ROOT + at).isDirectory() ? readdirSync(ROOT + at).flatMap((f) => walk(`${at.replace(/\/$/, '')}/${f}`)) : [at])

type Said = { at: string; text: string }

function web(file: string): Said[] {
  const src = ts.createSourceFile(file, readFileSync(ROOT + file, 'utf8'), ts.ScriptTarget.Latest, true)
  const out: Said[] = []
  const visit = (n: ts.Node) => {
    if (ts.isSourceFile(n)) return ts.forEachChild(n, visit)
    // A word alone is shown where it is a tag's text, or the value of a field that is drawn.
    let of: ts.Node = n.parent
    while (ts.isConditionalExpression(of) || ts.isJsxExpression(of) || ts.isParenthesizedExpression(of)) of = of.parent
    const jsx = ts.isJsxText(n) || (ts.isStringLiteral(n) && (ts.isJsxAttribute(of) || ts.isPropertyAssignment(of)) && /^(title|label|heading|placeholder|aria-label|tag|word|unit)$/.test(of.name.getText()))
    const part = n.kind === ts.SyntaxKind.TemplateHead || n.kind === ts.SyntaxKind.TemplateMiddle || n.kind === ts.SyntaxKind.TemplateTail
    if (jsx || part || ts.isStringLiteralLike(n)) {
      const raw = (n as ts.StringLiteralLike).text
      const words = raw.replace(/\s+/g, ' ')
      if (jsx || part || !/^sessions?$/.test(raw)) out.push({ at: `${file}:${src.getLineAndCharacterOfPosition(n.getStart()).line + 1}`, text: words })
    }
    ts.forEachChild(n, visit)
  }
  visit(src)
  return out
}

/** A Rust file's string literals, and the doc comments that clap shows as help; its tests and its other comments are nobody's. */
function rust(file: string): Said[] {
  const all = readFileSync(ROOT + file, 'utf8')
  const s = all.slice(0, all.search(/\n#\[cfg\(test\)\]\s*\n(#\[.*\n)*mod \w+ \{/) + 1 || undefined)
  const out: Said[] = []
  const say = (i: number, text: string) => out.push({ at: `${file}:${s.slice(0, i).split('\n').length}`, text: text.replace(/\\\n\s*/g, '').replace(/\\"/g, '"').replace(/\s+/g, ' ') })
  for (const m of s.matchAll(/\/\/.*|\/\*[\s\S]*?\*\/|\br(#*)"([\s\S]*?)"\1|"((?:\\[\s\S]|[^"\\])*)"|'(?:\\[^']*'|[^\\']')/g)) {
    const text = m[2] ?? m[3]
    if (text !== undefined && !/^sessions?$/.test(text)) say(m.index, text)
  }
  // A word alone that is counted or named to him: `plural(n, "session", "sessions")`.
  for (const m of s.matchAll(/\b(?:plural|count|long_enough|page_footer)\((?:[^()"]|\([^()]*\))*"(sessions?)"/g)) say(m.index, `${m[1]}, counted or named`)
  for (const m of s.matchAll(/#\[derive\([^)]*\b(?:Parser|Args|Subcommand|ValueEnum)\b[^)]*\)\][^{]*\{([\s\S]*?)\n\}/g))
    for (const d of m[1].matchAll(/^\s*\/\/\/ ?(.*)$/gm)) say(m.index + m[0].indexOf(m[1]) + d.index + 1, d[1])
  return out
}

test('nothing a person reads says "session" where a place, a task, a transcript or a conversation is meant', () => {
  const files = [...walk('cockpit/src').filter((f) => /\.tsx?$/.test(f) && !f.includes('protocol.gen')), ...RUST.flatMap(walk).filter((f) => f.endsWith('.rs') && !/tests|_test|\/examples\//.test(f))]
  const said = files.flatMap((f) => (f.endsWith('.rs') ? rust(f) : web(f)))
  assert.ok(said.length > 20_000, `${said.length} texts read`)
  const used = new Set<number>()
  const left = said.filter((x) => WORD.test(x.text.replace(TYPED, ''))).filter((x) => {
    const i = ALLOWED.findIndex(([f, t]) => x.at.startsWith(f) && x.text.includes(t))
    if (i >= 0) used.add(i)
    return i < 0
  })
  assert.deepEqual(left.map((x) => `${x.at}: ${x.text.slice(0, 160)}`), [], 'say what is meant; or, when it is a name somebody else gave, put it on the list with why')
  assert.deepEqual(ALLOWED.filter((_, i) => !used.has(i)).map(([f, t]) => `${f} ${t}`), [], 'a line of the list that allows nothing any more')
})
