//! 前端共享状态、常量与纯工具函数。

import { t, localizeError } from './i18n.js'

export const THEMES = () => TINT_THEMES_BASE.map(([value]) => [value, t(`theme.${value}`)])
const TINT_THEMES_BASE = [
  ['light_blue', '#2563EB'],
  ['light_green', '#059669'],
  ['light_red', '#E11D48'],
  ['light_cyan', '#0891B2'],
  ['light_orange', '#EA580C'],
]
export const TINT_THEMES = TINT_THEMES_BASE
export const THEME_LABELS = new Proxy({}, { get: (_, key) => t(`theme.${key}`) })
export const TASK_KIND_LABELS = new Proxy({}, { get: (_, key) => t(`task.${key}`) })

export const ARCHIVE_EXTS = ['zip', '7z', 'rar', 'iso', 'tar', 'gz', 'tgz', 'bz2', 'tbz2', 'xz', 'txz']
const ARCHIVE_SUFFIXES = [
  '.tar.gz', '.tar.bz2', '.tar.xz',
  '.zip', '.7z', '.rar', '.iso', '.tar', '.tgz', '.tbz2', '.tbz', '.gz', '.bz2', '.xz', '.txz',
]

export const RECENTS_KEY = 'sayhi.zip.recents.v1'
export const MAX_RECENTS = 10

export const state = {
  mode: 'files', // 'files' | 'browse'
  cwd: '',
  items: [],
  fileSelection: new Set(),
  lastFileIndex: null,
  fileSort: { key: 'name', dir: 1 },

  roots: [],
  treeExpanded: new Set(),
  treeChildren: {}, // path -> [RootDto-like dirs]
  treeLoading: new Set(),

  sidebarFold: { folders: true, sources: false, recents: false },
  sources: [],
  recents: [],
  fileExpanded: new Set(), // 右侧文件树已展开的目录
  fileChildren: {}, // path -> [RootDto-like items]
  fileLoading: new Set(),
  fileChecked: new Set(), // 文件树/文件夹树中勾选的顶层路径（下级自动视为选中）
  fileExcluded: new Set(), // 已勾选目录下单独取消的下级路径

  archive: null, // ArchiveInfoDto
  archivePath: null,
  archivePassword: '',
  entrySelection: new Set(),
  entryChecked: new Set(), // 归档树中勾选的顶层条目
  entryExcluded: new Set(), // 已勾选目录下单独取消的条目
  archiveExpanded: new Set(), // 归档树已展开的目录路径（默认全部折叠）
  lastEntryIndex: null,
  sort: { key: 'name', dir: 1 },

  settings: null,
  theme: 'system',
  language: 'zh',

  pathEditing: false,
  pathDraft: '',
  status: t('status.ready'),
  statusKind: 'muted',
  dialog: null,
  menuOpen: null,
  isMaximized: false,
  ignoreResizeSyncUntil: 0,
  task: null, // { kind, title, file, processed, total, cancelling }
  about: null, // { status, info, error, progress, downloaded }
  toast: null,
}

// ============================================================================
// 基本工具
// ============================================================================

export function esc(value) {
  return String(value ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;')
}

export function formatBytes(bytes) {
  const n = Number(bytes) || 0
  if (n <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  const i = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)))
  const value = n / Math.pow(1024, i)
  return `${value >= 100 || i === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[i]}`
}

// 各格式的经验压缩比（按压缩等级微调），仅用于对话框中的"预计大小"展示。
const COMPRESS_RATIOS = {
  zip: (level) => Math.max(0.35, 0.95 - 0.05 * level),
  '7z': (level) => Math.max(0.22, 0.8 - 0.055 * level),
  tar: () => 1,
  'tar.gz': () => 0.4,
  'tar.bz2': () => 0.32,
  'tar.xz': () => 0.26,
}

/// 根据格式与压缩等级估算压缩后大小（字节），结果仅供预览参考。
export function estimateCompressedSize(bytes, format, level) {
  const ratioFn = COMPRESS_RATIOS[format]
  const n = Number(bytes) || 0
  if (!ratioFn || n <= 0) return 0
  return Math.round(n * ratioFn(Math.min(9, Math.max(1, Number(level) || 6))))
}

export function formatDate(iso) {
  if (!iso) return '-'
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return String(iso)
  const pad = (n) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`
}

export function isWinPath(p) {
  return /^[A-Za-z]:[\\/]/.test(p) || p.startsWith('\\\\')
}

export function joinPath(dir, name) {
  if (!dir) return name
  const sep = isWinPath(dir) ? '\\' : '/'
  if (dir.endsWith('\\') || dir.endsWith('/')) return dir + name
  return dir + sep + name
}

export function baseName(p) {
  if (!p) return ''
  const trimmed = String(p).replace(/[\\/]+$/, '')
  if (!trimmed) return String(p)
  const idx = Math.max(trimmed.lastIndexOf('\\'), trimmed.lastIndexOf('/'))
  return idx >= 0 ? trimmed.slice(idx + 1) : trimmed
}

export function dirName(p) {
  if (!p) return ''
  const raw = String(p)
  if (/^[A-Za-z]:[\\/]?$/.test(raw)) return raw.endsWith('\\') || raw.endsWith('/') ? raw : `${raw}\\`
  if (raw === '/' || raw === '\\') return raw
  const trimmed = raw.replace(/[\\/]+$/, '')
  const idx = Math.max(trimmed.lastIndexOf('\\'), trimmed.lastIndexOf('/'))
  if (idx < 0) return ''
  if (idx === 2 && /^[A-Za-z]:/.test(trimmed)) return `${trimmed.slice(0, 3)}\\`
  return trimmed.slice(0, idx) || '/'
}

export function extOf(name) {
  const lower = String(name || '').toLowerCase()
  for (const suffix of ARCHIVE_SUFFIXES) {
    if (lower.endsWith(suffix)) return suffix.slice(1)
  }
  const idx = lower.lastIndexOf('.')
  return idx >= 0 ? lower.slice(idx + 1) : ''
}

/** 分卷压缩包后缀：`.001`、`.002`…（末段 3 位数字）。 */
function splitVolumeSuffix(name) {
  const m = /\.\d{3}$/.exec(String(name || ''))
  return m ? m[0] : null
}

export function isArchiveName(name) {
  const lower = String(name || '').toLowerCase()
  if (ARCHIVE_SUFFIXES.some((suffix) => lower.endsWith(suffix) && lower.length > suffix.length)) return true
  const vol = splitVolumeSuffix(lower)
  return !!vol && lower.length > vol.length
}

/** 解压 / 校验 / 修复的目标压缩包：浏览中的归档 > 文件树单击选中的压缩包 > 唯一压缩源。 */
export function currentExtractTarget() {
  if (state.mode === 'browse' && state.archivePath) return state.archivePath
  for (const p of state.fileSelection) {
    if (isArchiveName(baseName(p))) return p
  }
  if (state.sources.length === 1 && isArchiveName(baseName(state.sources[0]))) {
    return state.sources[0]
  }
  return null
}

/** 修复可用性：后端修复服务仅支持 ZIP 归档（分卷 .zip.001 等也不支持），按扩展名判断。 */
export function canRepairTarget() {
  const target = currentExtractTarget()
  return !!target && String(target).toLowerCase().endsWith('.zip')
}

export function stripArchiveExt(name) {
  let s = String(name || '')
  const vol = splitVolumeSuffix(s)
  if (vol) s = s.slice(0, s.length - vol.length)
  const lower = s.toLowerCase()
  for (const suffix of ARCHIVE_SUFFIXES) {
    if (lower.endsWith(suffix) && lower.length > suffix.length) {
      return s.slice(0, s.length - suffix.length)
    }
  }
  return String(name || '')
}

export function stripLastExt(name) {
  const s = String(name || '')
  const idx = s.lastIndexOf('.')
  return idx > 0 ? s.slice(0, idx) : s
}

export function samePath(a, b) {
  if (!a || !b) return false
  const norm = (p) => String(p).replaceAll('/', '\\').replace(/\\+$/, '').toLowerCase()
  return norm(a) === norm(b)
}

// ============================================================================
// 树形勾选（选中上级自动选中所有下级；选中下级时上级显示部分选中）
// ============================================================================

function normTreeKey(key, sep) {
  let s = String(key ?? '')
  if (sep === '\\') return s.replaceAll('/', '\\').replace(/\\+$/, '').toLowerCase()
  return s.replace(/^\/+|\/+$/g, '')
}

/** 返回 'checked' | 'indeterminate' | 'unchecked'。 */
export function treeCheckedState(key, checked, excluded, sep = '/') {
  const n = normTreeKey(key, sep)
  const c = new Set([...checked].map((v) => normTreeKey(v, sep)))
  const e = new Set([...excluded].map((v) => normTreeKey(v, sep)))
  const parts = n.split(sep)
  let selfChecked = false
  if (!e.has(n)) {
    selfChecked = c.has(n)
    if (!selfChecked) {
      for (let i = parts.length - 1; i >= 1; i--) {
        const ancestor = parts.slice(0, i).join(sep)
        if (e.has(ancestor)) break
        if (c.has(ancestor)) { selfChecked = true; break }
      }
    }
  }
  const pfx = `${n}${sep}`
  const hasCheckedDesc = [...c].some((v) => v.startsWith(pfx))
  const hasExcludedDesc = [...e].some((v) => v.startsWith(pfx))
  if (selfChecked && !hasExcludedDesc) return 'checked'
  if (selfChecked || hasCheckedDesc) return 'indeterminate'
  return 'unchecked'
}

/** 切换树节点勾选，级联处理其子级；返回切换后是否处于勾选态。 */
export function setTreeChecked(key, wantChecked, checked, excluded, sep = '/') {
  const n = normTreeKey(key, sep)
  const pfx = `${n}${sep}`
  for (const v of [...checked]) {
    const nv = normTreeKey(v, sep)
    if (nv === n || nv.startsWith(pfx)) checked.delete(v)
  }
  for (const v of [...excluded]) {
    const nv = normTreeKey(v, sep)
    if (nv === n || nv.startsWith(pfx)) excluded.delete(v)
  }
  if (wantChecked) checked.add(key)
  else excluded.add(key)
  return wantChecked
}

/** 由文件树勾选集合推导压缩源（仅保留顶层勾选路径，避免父子重复导致归档冲突）。 */
export function syncFileSources() {
  state.sources = [...state.fileChecked]
  state.sidebarFold.sources = state.sources.length > 0
}

export function setFileSource(path, on) {
  setTreeChecked(path, on, state.fileChecked, state.fileExcluded, '\\')
  syncFileSources()
}

/** 由归档树勾选集合推导实际选中的条目集合（供解压/删除使用）。 */
export function syncEntrySelection() {
  const entries = state.archive?.entries || []
  state.entrySelection = new Set(
    entries
      .filter((e) => treeCheckedState(e.name, state.entryChecked, state.entryExcluded, '/') === 'checked')
      .map((e) => e.name)
  )
}

export function setEntryChecked(name, on) {
  setTreeChecked(name, on, state.entryChecked, state.entryExcluded, '/')
  syncEntrySelection()
}

/** 多个路径的公共父目录（用于多选压缩的默认输出目录）。 */
export function commonParent(paths) {
  if (!paths.length) return ''
  const split = (p) => String(p).replace(/[\\/]+$/, '').split(/[\\/]+/)
  let parts = split(dirName(paths[0]))
  for (let i = 1; i < paths.length; i++) {
    const other = split(dirName(paths[i]))
    let k = 0
    while (k < parts.length && k < other.length && parts[k].toLowerCase() === other[k].toLowerCase()) k++
    parts = parts.slice(0, k)
  }
  let joined = parts.join('\\')
  if (/^[A-Za-z]:$/.test(joined)) joined += '\\'
  return joined || dirName(paths[0])
}

export function defaultExtractDest(archive) {
  const parent = dirName(archive)
  const stem = stripArchiveExt(baseName(archive)) || 'archive'
  return joinPath(parent, stem)
}

export function filtersForFormat(format) {
  if (!format) return null
  if (format.includes('.')) return [format.split('.').pop()]
  return [format]
}

export function formatExt(format) {
  return String(format || '').toLowerCase()
}

// ============================================================================
// 最近打开（localStorage）
// ============================================================================

export function loadRecents() {
  try {
    const raw = localStorage.getItem(RECENTS_KEY)
    const list = raw ? JSON.parse(raw) : []
    if (!Array.isArray(list)) return []
    const unique = []
    for (const item of list) {
      if (typeof item !== 'string' || !item.trim()) continue
      if (unique.some((existing) => samePath(existing, item))) continue
      unique.push(item)
    }
    return unique.slice(0, MAX_RECENTS)
  } catch {
    return []
  }
}

export function saveRecents() {
  try {
    localStorage.setItem(RECENTS_KEY, JSON.stringify(state.recents.slice(0, MAX_RECENTS)))
  } catch {
    /* localStorage 不可用时静默忽略 */
  }
}

export function addRecent(path) {
  state.recents = [path, ...state.recents.filter((p) => !samePath(p, path))].slice(0, MAX_RECENTS)
  saveRecents()
}

export function removeRecent(path) {
  state.recents = state.recents.filter((p) => !samePath(p, path))
  saveRecents()
}

// ============================================================================
// 草稿构造
// ============================================================================

export function newCompressDraft(sources, bundle = false) {
  const settings = state.settings || {}
  // 后端 SettingsDto 字段为 snake_case（与 config.yaml 一致）。
  const format = bundle ? 'zip' : (settings.default_format || 'zip')
  const level = Math.max(0, Math.min(9, Number(settings.default_level ?? 6)))
  const first = sources[0] || ''
  const folder = sources.length > 1 ? commonParent(sources) : (dirName(first) || state.cwd || '')
  const base = stripLastExt(baseName(first)) || `archive_${Date.now()}`
  const output = joinPath(folder, `${base}.${format}`)
  return {
    type: 'compress',
    bundle,
    sources: [...sources],
    format,
    level,
    password: '',
    split: '',
    output,
    outputCustom: false,
    stats: null,
    statsError: false,
  }
}

export function newSettingsDraft(settings) {
  const assocExts = (settings.associations || []).map((a) => a.ext)
  // 勾选框回显当前注册表中实际已关联的格式（与 GPUI 版一致），
  // 保存时由后端与 config.yaml 对比后补做新增/取消关联。
  const actualAssociated = (settings.associations || [])
    .filter((a) => a.associated)
    .map((a) => a.ext)
  return {
    theme: settings.theme,
    defaultFormat: settings.default_format || 'zip',
    defaultLevel: Number(settings.default_level ?? 6),
    defaultFolder: settings.default_folder || settings.resolved_default_folder || '',
    fileAssociations: settings.assoc_supported ? actualAssociated : [...(settings.file_associations || [])],
    shellMenu: !!settings.shell_menu,
    assocExts,
    originalTheme: settings.theme,
  }
}

// ============================================================================
// 主题与轻量 DOM 更新
// ============================================================================

export function applyTheme(theme) {
  state.theme = theme || 'system'
  document.documentElement.dataset.theme = state.theme
}

export function renderToastDom() {
  const root = document.getElementById('toast-root')
  if (!root) return
  const toast = state.toast
  if (!toast) {
    root.innerHTML = ''
    return
  }
  const kindCls = {
    success: 'bg-success-600 text-white',
    error: 'bg-error-600 text-white',
    warning: 'bg-warning-500 text-white',
    info: 'bg-accent text-white',
    muted: 'bg-slate-700 text-white',
  }[toast.kind] || 'bg-slate-700 text-white'
  root.innerHTML = `
    <div class="pointer-events-auto flex items-start gap-2 max-w-[520px] px-4 py-2.5 rounded-lg shadow-lg text-sm ${kindCls}">
      <span class="whitespace-pre-wrap break-words">${esc(toast.message)}</span>
      <button class="shrink-0 opacity-80 hover:opacity-100" data-action="toast-close" title="${t('common.close')}">✕</button>
    </div>`
}

/** 仅更新「关于」对话框中的下载进度条，避免重绘打断下载。 */
export function updateAboutProgressDom() {
  const p = state.about?.progress
  if (!p) return
  const bar = document.getElementById('about-progress-bar')
  const text = document.getElementById('about-progress-text')
  if (bar) bar.style.width = `${Math.max(0, Math.min(100, p.percent || 0))}%`
  if (text) {
    const done = formatBytes(p.downloaded)
    const total = p.total > 0 ? ` / ${formatBytes(p.total)}` : ''
    text.textContent = `${p.percent || 0}% · ${done}${total}`
  }
}

export function showToast(message, kind = 'info', duration = 4000) {
  if (state.toastTimer) clearTimeout(state.toastTimer)
  state.toast = { message: localizeError(message), kind }
  renderToastDom()
  state.toastTimer = setTimeout(() => {
    state.toast = null
    renderToastDom()
  }, duration)
}

export function setStatus(text, kind = 'muted') {
  state.status = localizeError(text)
  state.statusKind = kind
  const el = document.getElementById('status-text')
  if (el) {
    el.textContent = state.status
    el.className = `truncate flex-1 ${statusTextClass(kind)}`
  }
}

export function statusTextClass(kind) {
  switch (kind) {
    case 'success': return 'text-success-600'
    case 'warning': return 'text-warning-600'
    case 'error': return 'text-error-600'
    case 'info': return 'text-accent'
    default: return 'text-muted'
  }
}

export function statusBadgeClass(kind) {
  switch (kind) {
    case 'success': return 'badge badge-success'
    case 'warning': return 'badge badge-warning'
    case 'error': return 'badge badge-error'
    case 'info': return 'badge badge-info'
    default: return 'badge badge-muted'
  }
}

export function updateTaskDom() {
  const root = document.getElementById('progress-root')
  if (!root) return
  const task = state.task
  if (!task) {
    root.innerHTML = ''
    return
  }
  const total = Number(task.total) || 0
  const processed = Number(task.processed) || 0
  const percent = total > 0 ? Math.max(0, Math.min(100, Math.round((processed / total) * 100))) : 0
  const pctEl = root.querySelector('[data-progress-percent]')
  const barEl = root.querySelector('[data-progress-bar]')
  const fileEl = root.querySelector('[data-progress-file]')
  const statsEl = root.querySelector('[data-progress-stats]')
  const cancelBtn = root.querySelector('[data-progress-cancel]')
  if (pctEl) pctEl.textContent = `${percent}%`
  if (barEl) barEl.style.width = `${percent}%`
  if (fileEl) fileEl.textContent = task.file || t('common.preparing')
  if (statsEl) statsEl.textContent = `${formatBytes(processed)} / ${formatBytes(total)}`
  if (cancelBtn) {
    cancelBtn.disabled = !!task.cancelling
    cancelBtn.textContent = task.cancelling ? t('common.cancelling') : t('common.cancelTask')
  }
}
