// What a page at a size must hold, measured in the browser (GitHub issue 158): the arrangement its size has, columns
// that reach both margins, nothing past the edge and nothing that scrolls sideways, lines a person can read, and words
// that stand out from what is behind them, and in sight what the page is for (`sight`). It returns what is wrong, in words; an empty list is a pass.
import type { Browser } from './browser.ts'
import type { Arrangement } from '../../src/simple/frame/arrange.ts'

/** Runs in the page: no imports, nothing outside itself. */
function inPage(arr: string, contrast: boolean, sight: string[]): string[] {
  const out = new Set<string>()
  for (const q of sight) {
    const seen = [...document.querySelectorAll<HTMLElement>(q)].some((e) => { const r = e.getBoundingClientRect(); let h = Math.min(r.bottom, window.innerHeight) - Math.max(r.top, 0); for (let at = e.parentElement; at; at = at.parentElement) if (getComputedStyle(at).overflowY !== 'visible') { const c = at.getBoundingClientRect(); h = Math.min(h, Math.min(r.bottom, c.bottom) - Math.max(r.top, c.top)) } return r.width > 8 && h > 8 })
    if (!seen) out.add(`not in sight: ${q}`)
  }
  const name = (e: Element) => `${e.tagName.toLowerCase()}.${String((e as HTMLElement).className?.toString() ?? '').split(' ').slice(0, 3).join('.')} “${(e.textContent ?? '').trim().slice(0, 28)}”`
  const frame = document.querySelector<HTMLElement>('.sf-frame')!
  if (frame.dataset.arr !== arr) out.add(`the arrangement is ${frame.dataset.arr}, not ${arr}`)
  const W = window.innerWidth
  if (document.documentElement.scrollWidth > W) out.add('the page scrolls sideways')
  const page = document.querySelector<HTMLElement>('.sf-page')
  if (page) {
    const cs = getComputedStyle(page)
    const [l, r] = [parseFloat(cs.paddingLeft), parseFloat(cs.paddingRight)]
    if (l > 60 || r > 60) out.add(`side margins of ${l} and ${r} pixels`)
    const parts = [...page.querySelectorAll<HTMLElement>('.sf-col, .sf-charts, .sf-stands, .sf-aside')].map((e) => e.getBoundingClientRect()).filter((b) => b.width && b.height)
    if (parts.length && !page.querySelector('.no-words')) {
      const left = Math.min(...parts.map((b) => b.left)), right = Math.max(...parts.map((b) => b.right))
      if (left > l + 3) out.add(`${Math.round(left - l)} empty pixels at the left`)
      if (right < W - r - 3) out.add(`${Math.round(W - r - right)} empty pixels at the right`)
    }
  }
  const cx = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!
  const seen = new Map<string, number[]>()
  const rgba = (c: string) => { let v = seen.get(c); if (!v) { cx.clearRect(0, 0, 1, 1); cx.fillStyle = c; cx.fillRect(0, 0, 1, 1); v = [...cx.getImageData(0, 0, 1, 1).data].map((x, i) => (i === 3 ? x / 255 : x)); seen.set(c, v) } return v }
  const over = (a: number[], b: number[]) => [0, 1, 2].map((i) => a[i] * a[3] + b[i] * (1 - a[3])).concat(1)
  const behind = (e: Element | null): number[] => {
    const stack: number[][] = []
    for (let at = e; at; at = at.parentElement) { const s = getComputedStyle(at); if (s.backgroundImage !== 'none' && !at.classList.contains('wk-group-h')) return []; const c = rgba(s.backgroundColor); if (c[3] > 0) stack.push(c); if (c[3] === 1) break }
    return stack.reverse().reduce((a, b) => over(b, a), [255, 255, 255, 1])
  }
  const light = (c: number[]) => { const f = c.slice(0, 3).map((x) => { x /= 255; return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4 }); return 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2] }
  for (const e of document.querySelectorAll<HTMLElement>('.sf-frame *')) {
    if (e.closest('svg, canvas, .sr-only, .recharts-wrapper') || !e.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) continue
    const b = e.getBoundingClientRect()
    if (!b.width || !b.height) continue
    const s = getComputedStyle(e)
    if (/auto|scroll/.test(s.overflowX) && s.scrollbarWidth !== 'none' && e.scrollWidth > e.clientWidth + 1 && !e.querySelector('table') && !('slides' in e.dataset)) out.add(`scrolls sideways: ${name(e)}`)
    let clipped = false
    for (let at = e.parentElement; at && !clipped; at = at.parentElement) clipped = getComputedStyle(at).overflowX !== 'visible' && at !== frame
    if (b.right > W + 1 && !clipped) out.add(`past the edge: ${name(e)}`)
    const own = [...e.childNodes].some((n) => n.nodeType === 3 && n.textContent!.trim().length > 1)
    if (!own) continue
    const size = parseFloat(s.fontSize)
    if (size < 9.5) out.add(`too small to read, ${size} px: ${name(e)}`)
    // About two characters fit the font's height, so this is the line's length in characters; a line that holds little is no matter.
    if ((e.textContent ?? '').length > 110 && s.whiteSpace !== 'nowrap' && !e.closest('table') && b.width / (size * 0.5) > 112) out.add(`a line of about ${Math.round(b.width / (size * 0.5))} characters: ${name(e)}`)
    if (contrast && !(e as HTMLButtonElement).disabled && b.top < window.innerHeight) {
      const back = behind(e)
      if (back.length) {
        const ink = over(rgba(s.color), back)
        const [hi, lo] = [light(ink), light(back)].sort((x, y) => y - x)
        const c = (hi + 0.05) / (lo + 0.05)
        if (c < (size >= 18.5 || (size >= 14 && Number(s.fontWeight) >= 700) ? 3 : 4.45)) out.add(`contrast ${c.toFixed(1)}: ${name(e)}`)
      }
    }
  }
  return [...out].slice(0, 12)
}

export const measure = (b: Browser, arr: Arrangement, contrast: boolean, sight: string[] = []): Promise<string[]> => b.eval<string[]>(`(${inPage.toString()})(${JSON.stringify(arr)}, ${contrast}, ${JSON.stringify(sight)})`)
