//! 系统文件/文件夹图标：按需批量向后端请求 SHGetFileInfo 小图标（PNG data URL）。
//! 图标按 key 缓存；首次显示 SVG 占位，图标返回后原地替换，避免整页重绘打断操作。

import { call } from './api.js'
import { esc } from './state.js'

const MAX_CACHE = 4000
const BATCH_SIZE = 64
const cache = new Map() // key -> data URL | null（null 表示系统无此图标）
const pending = new Map() // key -> request
let flushTimer = null

export function sysIconKey(path, { isDir = false, open = false, byName = false } = {}) {
  return `${byName ? 'n' : 'p'}|${isDir ? 'd' : 'f'}|${open ? 'o' : 'c'}|${path}`
}

/** 登记一次图标需求（同 key 只请求一次），返回缓存键。 */
export function sysIconRequest(path, opts = {}) {
  const key = sysIconKey(path, opts)
  if (!cache.has(key) && !pending.has(key)) {
    pending.set(key, {
      key,
      path: String(path || ''),
      isDir: !!opts.isDir,
      open: !!opts.open,
      byName: !!opts.byName,
    })
    if (!flushTimer) flushTimer = setTimeout(flushIcons, 8)
  }
  return key
}

/** 渲染图标占位或已缓存的系统图标；fallback 为首次渲染时的内联 SVG。 */
export function sysIconHtml(path, opts = {}, cls = 'w-4 h-4 shrink-0', fallback = '') {
  const key = sysIconRequest(path, opts)
  const src = cache.get(key)
  const inner = src
    ? `<img class="w-full h-full object-contain" src="${src}" alt="" draggable="false" />`
    : fallback
  return `<span class="${cls} inline-flex items-center justify-center shrink-0" data-sysicon-key="${esc(key)}">${inner}</span>`
}

function applyIcon(key, src) {
  if (cache.size >= MAX_CACHE) {
    let dropped = 0
    for (const k of cache.keys()) {
      cache.delete(k)
      if (++dropped >= 500) break
    }
  }
  cache.set(key, src)
  if (!src) return
  for (const el of document.querySelectorAll('[data-sysicon-key]')) {
    if (el.dataset.sysiconKey !== key) continue
    el.innerHTML = `<img class="w-full h-full object-contain" src="${src}" alt="" draggable="false" />`
  }
}

async function flushIcons() {
  flushTimer = null
  if (!pending.size) return
  const items = [...pending.values()]
  pending.clear()
  for (let i = 0; i < items.length; i += BATCH_SIZE) {
    const batch = items.slice(i, i + BATCH_SIZE)
    const res = await call('get_system_icons', { requests: batch })
    if (!res.ok) continue // IPC 异常不缓存，下次渲染可重试
    const data = res.data || {}
    for (const req of batch) {
      const url = data[req.key]
      applyIcon(
        req.key,
        typeof url === 'string' && url.startsWith('data:image/png;base64,') ? url : null,
      )
    }
  }
}
