//! 主界面渲染：菜单栏 / 工具栏 / 侧边栏 / 路径栏 / 表格 / 状态栏 /
//! 进度弹层 / 对话框根 / Toast 根。

import {
  state, esc, formatBytes, formatDate, baseName, samePath, isArchiveName, extOf, treeCheckedState,
  currentExtractTarget, canRepairTarget, statusTextClass, THEME_LABELS, TASK_KIND_LABELS, renderToastDom, updateTaskDom,
} from './state.js'
import { icon } from './icons.js'
import { colorIcon } from './color_icons.js'
import { sysIconHtml } from './sysicons.js'
import { renderDialogHtml } from './dialogs.js'
import logoUrl from './assets/logo.png'
import { t } from './i18n.js'

// ============================================================================
// 排序选择器（与 actions 共用，保证行号一致）
// ============================================================================

function cmpName(a, b) {
  return String(a).localeCompare(String(b), 'zh-CN', { numeric: true, sensitivity: 'base' })
}

function cmpDate(a, b) {
  const ta = a ? Date.parse(a) : NaN
  const tb = b ? Date.parse(b) : NaN
  if (Number.isNaN(ta) && Number.isNaN(tb)) return 0
  if (Number.isNaN(ta)) return 1
  if (Number.isNaN(tb)) return -1
  return ta - tb
}

function sortFileItems(list) {
  const { key, dir } = state.fileSort
  return [...list].sort((a, b) => {
    if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1
    let c = 0
    if (key === 'size') c = (a.size || 0) - (b.size || 0)
    else if (key === 'modified') c = cmpDate(a.modified, b.modified)
    else if (key === 'type') c = cmpName(extOf(a.name), extOf(b.name))
    else c = cmpName(a.name, b.name)
    if (c === 0) c = cmpName(a.name, b.name)
    return c * dir
  })
}

export function getSortedFiles() {
  return sortFileItems(state.items)
}

/** 本地文件树可见行（按展开状态生成，带缩进层级）。 */
export function getVisibleFileRows() {
  const visible = []
  const visit = (items, depth) => {
    for (const item of sortFileItems(items)) {
      visible.push({ item, depth })
      if (item.is_dir && state.fileExpanded.has(item.path)) {
        visit(state.fileChildren[item.path] || [], depth + 1)
      }
    }
  }
  visit(state.items, 0)
  return visible
}

export function getSortedEntries() {
  const { key, dir } = state.sort
  const list = [...(state.archive?.entries || [])]
  list.sort((a, b) => {
    if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1
    let c = 0
    if (key === 'size') c = (a.size || 0) - (b.size || 0)
    else if (key === 'compressed') c = (a.compressed_size || 0) - (b.compressed_size || 0)
    else if (key === 'ratio') c = (a.ratio ?? -1) - (b.ratio ?? -1)
    else if (key === 'modified') c = cmpDate(a.modified, b.modified)
    else c = cmpName(a.name, b.name)
    if (c === 0) c = cmpName(a.name, b.name)
    return c * dir
  })
  return list
}

export function hasExtractTarget() {
  return !!currentExtractTarget()
}

// ============================================================================
// 菜单栏
// ============================================================================

function buildMenus() {
  const canSources = state.sources.length > 0
  const canArchive = !!state.archivePath
  const canExtract = hasExtractTarget()
  const canRepair = canRepairTarget()
  const canDelete = state.mode === 'browse' && canArchive && state.entrySelection.size > 0
  return [
    {
      id: 'file', label: t('menu.file'), items: [
        { label: t('menu.openArchive'), action: 'open-archive', shortcut: 'Ctrl+O' },
        { label: t('menu.newCompress'), action: 'new-compress' },
        { label: t('menu.importBundle'), action: 'import-bundle' },
        { label: t('menu.exportBundle'), action: 'export-bundle', disabled: !canSources },
        { sep: true },
        { label: t('menu.openDefaultFolder'), action: 'open-default-folder' },
        { label: t('menu.quit'), action: 'quit' },
      ],
    },
    {
      id: 'op', label: t('menu.op'), items: [
        { label: t('menu.compress'), action: 'open-compress', shortcut: 'Ctrl+N', disabled: !canSources },
        { label: t('menu.bundleSelected'), action: 'open-bundle', disabled: !canSources },
        { label: t('menu.extract'), action: 'open-extract', shortcut: 'Ctrl+E', disabled: !canExtract },
        { sep: true },
        { label: t('menu.test'), action: 'test', shortcut: 'Ctrl+T', disabled: !canExtract },
        { label: t('menu.repair'), action: 'repair', shortcut: 'Ctrl+R', disabled: !canRepair },
        { label: t('menu.deleteSelected'), action: 'delete', shortcut: 'Delete', disabled: !canDelete },
      ],
    },
    {
      id: 'select', label: t('menu.select'), items: [
        { label: t('menu.selectAll'), action: 'select-all', shortcut: 'Ctrl+A' },
        { label: t('menu.clearSources'), action: 'clear-sources', shortcut: 'Ctrl+L', disabled: !canSources },
        { sep: true },
        { label: t('menu.refresh'), action: 'refresh', shortcut: 'F5' },
      ],
    },
    {
      id: 'settings', label: t('menu.settings'), action: 'open-settings',
    },
    {
      id: 'help', label: t('menu.help'), items: [
        { label: t('menu.shortcuts'), action: 'show-shortcuts', shortcut: 'F1' },
        { label: t('menu.about', { name: t('app.name') }), action: 'show-about' },
      ],
    },
  ]
}

function renderMenuBar() {
  const menus = buildMenus()
  const itemsHtml = menus.map((menu) => {
    const open = state.menuOpen === menu.id
    const popup = menu.items && open ? `<div class="menu-pop">${menu.items.map((item) => {
      if (item.sep) return '<div class="menu-sep"></div>'
      return `<button class="menu-item" data-action="${item.action}" ${item.disabled ? 'disabled' : ''}>
        <span>${esc(item.label)}</span>${item.shortcut ? `<kbd>${esc(item.shortcut)}</kbd>` : ''}
      </button>`
    }).join('')}</div>` : ''
    return `<div class="relative" data-menu-root>
      <button class="menu-btn ${open ? 'bg-hover' : ''}" data-action="${menu.action || 'toggle-menu'}" ${menu.action ? '' : `data-menu="${menu.id}"`}>${esc(menu.label)}</button>
      ${popup}
    </div>`
  }).join('')

  // 手机端：全部菜单项合并为一个从菜单栏向下展开的弹出菜单。
  const mobilePopup = state.menuOpen === 'mobile' ? `
    <div class="absolute left-0 right-0 top-full bg-surface border-b border-line rounded-b-lg shadow-lg z-40 p-2 max-h-[70vh] overflow-y-auto" data-tauri-drag-region="false">
      ${menus.map((menu) => `
        <div class="mb-1">
          ${menu.action
            ? `<button class="menu-item rounded" data-action="${menu.action}"><span>${esc(menu.label)}</span></button>`
            : `<div class="px-2 py-1 text-[11px] font-semibold text-muted">${esc(menu.label)}</div>
          ${menu.items.filter((it) => !it.sep).map((item) => `
            <button class="menu-item rounded" data-action="${item.action}" ${item.disabled ? 'disabled' : ''}>
              <span>${esc(item.label)}</span>${item.shortcut ? `<kbd>${esc(item.shortcut)}</kbd>` : ''}
            </button>`).join('')}`}
        </div>`).join('')}
    </div>` : ''
  const backdrop = state.menuOpen === 'mobile'
    ? '<div class="fixed inset-0 top-8 z-20" data-action="close-menu"></div>'
    : ''

  const winCtrl = (action, iconName, label, extra = '') => `
    <button class="win-btn ${extra}" data-action="${action}" title="${label}" data-tauri-drag-region="false">
      ${icon(iconName, 'w-3.5 h-3.5')}
    </button>`
  // Tauri 2 拖拽区：header 为 deep（整条菜单栏空白处可拖动窗口），
  // 菜单按钮、窗口控制按钮及移动端弹出菜单显式 false，避免误触发拖动。
  return `<header class="h-8 shrink-0 flex items-center gap-0.5 pl-2 bg-bar border-b border-line select-none relative z-30" data-tauri-drag-region="deep">
    <div class="flex items-center gap-1.5 pr-2 mr-1 border-r border-line cursor-default">
      <img src="${esc(logoUrl)}" alt="" class="w-6 h-6 rounded object-cover" draggable="false" />
      <span class="text-xs font-semibold tracking-wide cursor-default">${t('app.name')}</span>
    </div>
    <div class="hidden md:flex items-center gap-0.5 cursor-default" data-tauri-drag-region="false">${itemsHtml}</div>
    <button class="menu-btn md:hidden" data-action="toggle-menu" data-menu="mobile" title="${t('menu.mobileMenu')}" data-tauri-drag-region="false">${icon('menu', 'w-4 h-4 inline-block')}</button>
    <div class="flex-1 h-full cursor-default" data-tauri-drag-region="true"></div>
    <div class="flex items-center h-full shrink-0" data-tauri-drag-region="false">
      ${winCtrl('win-min', 'win-min', t('win.minimize'))}
      ${winCtrl('win-max', state.isMaximized ? 'win-restore' : 'win-max', state.isMaximized ? t('win.restore') : t('win.maximize'))}
      ${winCtrl('win-close', 'close', t('win.close'), 'win-btn-close')}
    </div>
    ${mobilePopup}
  </header>${backdrop}`
}

// ============================================================================
// 工具栏
// ============================================================================

/** 工具栏各按钮的禁用态（压缩需已选压缩源；解压/校验需有目标压缩包；修复还需目标是 ZIP）。 */
export function toolbarDisabled() {
  const canExtract = hasExtractTarget()
  const canDelete = !!state.archivePath && state.entrySelection.size > 0
  return {
    compress: state.sources.length === 0,
    extract: !canExtract,
    test: !canExtract,
    repair: !canRepairTarget(),
    delete: !canDelete,
  }
}

/** 行选中等不重建 DOM 的场景下，原地同步工具栏按钮可用态。 */
export function syncToolbarState() {
  const disabled = toolbarDisabled()
  for (const [id, isDisabled] of Object.entries(disabled)) {
    const el = document.getElementById(`toolbar-${id}`)
    if (el) el.disabled = isDisabled
  }
}

function renderToolbar() {
  const btn = (id, action, iconName, label, disabled = false) => `
    <button id="toolbar-${id}" class="toolbar-btn" data-action="${action}" title="${label}" ${disabled ? 'disabled' : ''}>
      ${colorIcon(iconName, 'w-[32px] h-[32px] md:w-[60px] md:h-[60px]')}
      <span class="toolbar-label">${label}</span>
    </button>`
  const disabled = toolbarDisabled()
  return `<div class="h-[64px] md:h-[88px] shrink-0 flex items-center gap-0.5 md:gap-1 px-1 md:px-2 bg-bar border-b border-line select-none">
    ${btn('open', 'open-archive', 'folder-open', t('btn.open'))}
    ${btn('compress', 'open-compress', 'archive', t('btn.compress'), disabled.compress)}
    ${btn('extract', 'open-extract', 'extract', t('btn.extract'), disabled.extract)}
    ${btn('test', 'test', 'test', t('btn.test'), disabled.test)}
    ${btn('repair', 'repair', 'repair', t('btn.repair'), disabled.repair)}
    ${btn('delete', 'delete', 'delete', t('btn.delete'), disabled.delete)}
    <div class="w-px h-5 md:h-7 bg-line mx-0.5 md:mx-1"></div>
    ${btn('settings', 'open-settings', 'settings', t('btn.settings'))}
  </div>`
}

// ============================================================================
// 侧边栏
// ============================================================================

function triCheckbox(tri, attrs) {
  return `<input type="checkbox" ${attrs}${tri === 'checked' ? ' checked' : ''}${tri === 'indeterminate' ? ' data-tristate="indeterminate"' : ''} />`
}

function renderTreeNodes(depth, nodes, out) {
  for (const node of nodes) {
    const path = node.path
    const expanded = state.treeExpanded.has(path)
    const loading = state.treeLoading.has(path)
    const active = state.mode === 'files' && samePath(state.cwd, path)
    const pad = 4 + depth * 13
    out.push(`<div class="flex items-center h-[26px] rounded hover:bg-hover pr-1" style="padding-left:${pad}px">
      <button class="w-4 h-4 shrink-0 flex items-center justify-center text-muted hover:text-fg" data-action="tree-toggle" data-path="${esc(path)}" title="${expanded ? t('btn.collapse') : t('btn.expand')}">
        ${icon(expanded ? 'chevron-down' : 'chevron-right', 'w-3 h-3')}
      </button>
      <button class="flex-1 min-w-0 flex items-center gap-1 text-left text-[13px] truncate ml-0.5 ${active ? 'text-accent font-medium' : ''}" data-action="navigate" data-path="${esc(path)}" title="${esc(path)}">
        ${sysIconHtml(path, { isDir: true }, 'w-3.5 h-3.5 shrink-0', icon('folder', `w-3.5 h-3.5 shrink-0 ${active ? 'text-accent' : 'text-muted'}`))}
        <span class="truncate">${esc(node.label || baseName(path) || path)}</span>
      </button>
    </div>`)
    if (expanded) {
      if (loading) {
        out.push(`<div class="text-[11px] text-muted py-0.5" style="padding-left:${pad + 20}px">${t('sidebar.loading')}</div>`)
      } else {
        const children = state.treeChildren[path] || []
        if (!children.length) {
          out.push(`<div class="text-[11px] text-muted py-0.5" style="padding-left:${pad + 20}px">${t('sidebar.noSubfolders')}</div>`)
        } else {
          renderTreeNodes(depth + 1, children, out)
        }
      }
    }
  }
}

function sidebarSection(id, title, body, extra = '') {
  const open = state.sidebarFold[id]
  // 展开的三个栏目各占等分高度并各自滚动；折叠栏目只保留标题行。
  return `<section class="${id === 'folders' ? 'hidden md:flex' : 'flex'} flex-col border-b border-line/70 ${open ? 'flex-1 min-h-0 min-w-0' : 'shrink-0'}">
    <div class="flex items-center shrink-0">
      <button class="sidebar-header flex-1" data-action="toggle-sidebar" data-section="${id}">
        <span class="flex items-center gap-1">${icon(open ? 'chevron-down' : 'chevron-right', 'w-3 h-3')}${esc(title)}</span>
      </button>
      ${extra}
    </div>
    ${open ? `<div class="px-1.5 pb-2 flex-1 min-h-0 overflow-y-auto" data-sidebar-scroll="${id}">${body}</div>` : ''}
  </section>`
}

function renderSidebar() {
  // 文件夹树
  const treeOut = []
  if (state.roots.length) renderTreeNodes(0, state.roots, treeOut)
  const foldersBody = treeOut.length
    ? treeOut.join('')
    : `<div class="px-2 py-1 text-xs text-muted">${t('sidebar.loading')}</div>`

  // 压缩源
  const sourcesBody = state.sources.length ? state.sources.map((p) => `
    <div class="group flex items-center gap-1 h-[28px] px-1.5 rounded hover:bg-hover">
      <button class="flex-1 min-w-0 flex items-center gap-1.5 text-left text-[13px]" data-action="reveal-source" data-path="${esc(p)}" title="${esc(p)}">
        ${sysIconHtml(p, { isDir: false }, 'w-3.5 h-3.5 shrink-0', icon('file', 'w-3.5 h-3.5 shrink-0 text-accent'))}
        <span class="truncate">${esc(baseName(p))}</span>
      </button>
      <button class="w-5 h-5 shrink-0 rounded flex items-center justify-center text-muted hover:text-error-600 hover:bg-error-50 opacity-60 group-hover:opacity-100" data-action="remove-source" data-path="${esc(p)}" title="${t('btn.removeSource')}">${icon('close', 'w-3 h-3')}</button>
    </div>`).join('') : `<div class="px-2 py-1 text-xs text-muted">${t('sidebar.noSources')}</div>`
  const sourcesExtra = `<div class="flex items-center gap-0.5 pr-1.5">
    <button class="w-6 h-6 rounded flex items-center justify-center text-muted hover:bg-hover hover:text-fg disabled:opacity-40 disabled:pointer-events-none" data-action="export-bundle" title="${t('btn.exportBundle')}"${state.sources.length ? '' : ' disabled'}>${icon('downloads', 'w-3.5 h-3.5')}</button>
  </div>`
  const sourcesActions = state.sources.length ? `<div class="flex gap-1 px-1 mt-1.5">
      <button class="btn btn-secondary btn-sm flex-1" data-action="open-compress">${t('btn.compress')}</button>
      <button class="btn btn-secondary btn-sm flex-1" data-action="clear-sources">${t('btn.clear')}</button>
    </div>` : ''

  // 最近打开
  const recentsBody = state.recents.length ? state.recents.map((p) => `
    <div class="group flex items-center gap-1 h-[28px] px-1.5 rounded hover:bg-hover">
      <button class="flex-1 min-w-0 flex items-center gap-1.5 text-left text-[13px]" data-action="open-recent" data-path="${esc(p)}" title="${esc(p)}">
        ${icon('archive', 'w-3.5 h-3.5 shrink-0 text-muted')}
        <span class="truncate">${esc(baseName(p))}</span>
      </button>
      <button class="w-5 h-5 shrink-0 rounded flex items-center justify-center text-muted hover:text-error-600 hover:bg-error-50 opacity-60 group-hover:opacity-100" data-action="remove-recent" data-path="${esc(p)}" title="${t('btn.removeRecent')}">${icon('close', 'w-3 h-3')}</button>
    </div>`).join('') : `<div class="px-2 py-1 text-xs text-muted">${t('sidebar.noRecents')}</div>`

  return `<aside class="order-2 md:order-none w-full h-[200px] md:h-auto shrink-0 bg-panel border-t md:border-t-0 md:border-r md:w-[232px] border-line flex flex-col overflow-hidden select-none">
    ${sidebarSection('folders', t('sidebar.folders'), foldersBody)}
    ${sidebarSection('sources', t('sidebar.sources', { n: state.sources.length }), sourcesBody + sourcesActions, sourcesExtra)}
    ${sidebarSection('recents', t('sidebar.recents'), recentsBody)}
  </aside>`
}

// ============================================================================
// 路径栏 / 表格
// ============================================================================

function badge(text, cls = 'badge-info') {
  return `<span class="badge ${cls}">${esc(text)}</span>`
}

/** 将当前目录拆为可点击的层级面包屑（首项为根目录）。 */
function pathCrumbs(cwd) {
  const crumbs = [{ label: t('path.disks'), path: '' }]
  const raw = String(cwd || '').replace(/[\\/]+$/, '')
  if (!raw) return crumbs
  const parts = raw.split(/[\\/]+/).filter(Boolean)
  if (/^[A-Za-z]:/.test(raw) || raw.startsWith('\\\\')) {
    if (raw.startsWith('\\\\')) {
      const unc = `\\\\${parts.slice(0, 2).join('\\')}`
      crumbs.push({ label: unc, path: unc })
      for (let i = 2; i < parts.length; i++) {
        crumbs.push({ label: parts[i], path: `${unc}\\${parts.slice(2, i + 1).join('\\')}` })
      }
    } else {
      const drive = `${parts[0]}\\`
      crumbs.push({ label: parts[0], path: drive })
      for (let i = 1; i < parts.length; i++) {
        crumbs.push({ label: parts[i], path: `${drive}${parts.slice(1, i + 1).join('\\')}` })
      }
    }
  } else {
    let acc = ''
    for (const part of parts) {
      acc += `/${part}`
      crumbs.push({ label: part, path: acc })
    }
  }
  return crumbs
}

function renderPathBar() {
  if (state.mode === 'browse' && state.archive) {
    const a = state.archive
    const badges = [badge(a.format_display || a.format, 'badge-info')]
    if (!a.supports_write) badges.push(badge(t('common.readonly'), 'badge-muted'))
    if (a.is_encrypted) badges.push(badge(t('common.encrypted'), 'badge-warning'))
    if (a.is_split) badges.push(badge(t('common.split'), 'badge-warning'))
    return `<div class="h-10 shrink-0 flex items-center gap-2 px-3 border-b border-line bg-bar">
      <div class="flex items-center gap-1.5 min-w-0 flex-1">
        ${icon('archive', 'w-4 h-4 shrink-0 text-accent')}
        <span class="text-sm font-medium truncate" title="${esc(a.archive)}">${esc(baseName(a.archive))}</span>
        <span class="flex items-center gap-1 shrink-0">${badges.join('')}</span>
      </div>
      <button class="btn btn-secondary btn-sm shrink-0" data-action="back-to-files" title="${t('btn.backToFiles')}">${icon('folder-open', 'w-3.5 h-3.5')}${t('btn.backToFiles')}</button>
      <button class="btn btn-secondary btn-sm shrink-0" data-action="open-extract">${icon('extract', 'w-3.5 h-3.5')}${t('btn.extract')}</button>
      <button class="btn btn-secondary btn-sm shrink-0" data-action="refresh" title="${t('btn.refreshArchive')}">${icon('refresh', 'w-3.5 h-3.5')}</button>
    </div>`
  }
  const atRoots = state.mode === 'files' && !state.cwd
  const crumbs = pathCrumbs(state.cwd)
  const pathArea = state.pathEditing
    ? `<input id="path-input" class="input input-sm flex-1 min-w-0 font-mono" type="text" data-field="pathInput" data-enter="navigate-path"
        value="${esc(state.pathDraft)}" placeholder="${t('path.enterHint')}" spellcheck="false" />
      <button class="btn btn-secondary btn-sm shrink-0" data-action="cancel-path-edit" title="${t('path.cancelEdit')}">${t('btn.cancel')}</button>`
    : `<div class="flex-1 min-w-0 flex items-center gap-0.5 overflow-x-auto whitespace-nowrap text-xs cursor-pointer rounded-md px-1.5 py-1 hover:bg-hover/50" data-action="edit-path" title="${t('path.editHint')}">
        ${crumbs.map((c, i) => `
          ${i > 0 ? '<span class="text-muted/60 px-0.5 shrink-0">›</span>' : ''}
          <button class="px-1.5 py-0.5 rounded shrink-0 ${i === crumbs.length - 1 ? 'text-fg font-medium' : 'text-muted hover:bg-hover hover:text-fg'}" data-action="path-crumb" data-path="${esc(c.path)}" title="${esc(c.path || t('path.disks'))}">${esc(c.label)}</button>`).join('')}
      </div>`
  return `<div class="h-10 shrink-0 flex items-center gap-2 px-3 border-b border-line bg-bar">
    <span class="text-xs text-muted shrink-0">${t('path.label')}</span>
    ${pathArea}
    <button class="btn btn-secondary btn-sm shrink-0" data-action="go-up" ${atRoots ? 'disabled' : ''} title="${atRoots ? t('path.atTop') : t('path.parent')}">${icon('up', 'w-3.5 h-3.5')}${t('btn.up')}</button>
  </div>`
}

function sortArrow(active, dir) {
  if (!active) return '<span class="text-muted/40 ml-0.5">↕</span>'
  return `<span class="text-accent ml-0.5">${dir > 0 ? '▲' : '▼'}</span>`
}

function thSort(action, key, label, sort, cls = '') {
  const active = sort.key === key
  return `<th class="table-header sortable ${cls}" data-action="${action}" data-key="${key}">
    <span class="inline-flex items-center">${label}${sortArrow(active, sort.dir)}</span>
  </th>`
}

function renderFilesTable() {
  const visible = getVisibleFileRows()
  const tris = visible.map(({ item }) => treeCheckedState(item.path, state.fileChecked, state.fileExcluded, '\\'))
  const allChecked = visible.length > 0 && tris.every((t) => t === 'checked')
  const allTri = allChecked ? 'checked' : (tris.some((t) => t !== 'unchecked') ? 'indeterminate' : 'unchecked')
  const rows = visible.map(({ item, depth }, idx) => {
    const selected = state.fileSelection.has(item.path)
    const tri = tris[idx]
    const expanded = state.fileExpanded.has(item.path)
    const loading = state.fileLoading.has(item.path)
    const archive = !item.is_dir && isArchiveName(item.name)
    const typeLabel = item.is_dir ? t('table.folder') : (archive ? t('table.archiveType', { ext: extOf(item.name).toUpperCase() }) : t('table.file'))
    const toggle = item.is_dir
      ? `<button class="w-4 h-4 shrink-0 flex items-center justify-center text-muted hover:text-fg" data-action="file-tree-toggle" data-path="${esc(item.path)}" title="${expanded ? t('btn.collapse') : t('btn.expand')}">${icon(expanded ? 'chevron-down' : 'chevron-right', 'w-3 h-3')}</button>`
      : '<span class="w-4 h-4 shrink-0 inline-block"></span>'
    return `<tr class="table-row ${selected ? 'selected' : ''}" data-row-type="file" data-index="${idx}" data-path="${esc(item.path)}">
      <td class="table-cell">
        <span class="inline-flex items-center gap-1.5 max-w-full" style="padding-left:${depth * 14}px" title="${esc(item.path)}">
          ${toggle}
          ${triCheckbox(tri, `data-field="source-check" data-path="${esc(item.path)}" title="${t('btn.addRemoveSource')}"`)}
          ${sysIconHtml(item.path, { isDir: item.is_dir }, 'w-4 h-4 shrink-0', item.is_dir ? icon('folder', 'w-4 h-4 text-accent shrink-0') : (archive ? icon('archive', 'w-4 h-4 text-warning-600 shrink-0') : icon('file', 'w-4 h-4 text-muted shrink-0')))}
          <span class="truncate">${esc(item.name)}</span>
          ${loading ? `<span class="text-[11px] text-muted shrink-0">${t('common.loading')}</span>` : ''}
        </span>
      </td>
      <td class="table-cell text-right tabular-nums">${item.is_dir ? '-' : formatBytes(item.size)}</td>
      <td class="table-cell text-muted">${formatDate(item.modified)}</td>
      <td class="table-cell text-muted">${esc(typeLabel)}</td>
    </tr>`
  }).join('')

  // min-w 保证窄屏（移动端）下名称列仍有足够宽度，超出部分由 #table-scroll 底部横向滚动条查看。
  return `<table class="w-full min-w-[560px] table-fixed border-collapse text-fg">
    <colgroup>
      <col /><col style="width:92px" /><col style="width:132px" /><col style="width:96px" />
    </colgroup>
    <thead class="sticky top-0 z-10">
      <tr>
        <th class="table-header">
          <span class="inline-flex items-center gap-2">
            ${triCheckbox(allTri, `data-field="all-sources" title="${t('btn.allSources')}"`)}
            <button class="inline-flex items-center hover:text-fg" data-action="sort-files" data-key="name">${t('table.name')}${sortArrow(state.fileSort.key === 'name', state.fileSort.dir)}</button>
          </span>
        </th>
        ${thSort('sort-files', 'size', t('table.size'), state.fileSort, 'text-right')}
        ${thSort('sort-files', 'modified', t('table.modified'), state.fileSort)}
        ${thSort('sort-files', 'type', t('table.type'), state.fileSort)}
      </tr>
    </thead>
    <tbody>${rows || `<tr><td colspan="4" class="py-14 text-center text-sm text-muted">${t('table.emptyFolder')}</td></tr>`}</tbody>
  </table>`
}

/** 按当前展开状态生成可见的归档树行（默认仅显示第一级条目）。 */
export function getVisibleEntryRows() {
  const entries = getSortedEntries()
  const order = new Map()
  const nodes = new Map()
  entries.forEach((entry, i) => {
    const key = String(entry.name || '').replace(/\/+$/, '')
    if (!key || nodes.has(key)) return
    order.set(key, i)
    nodes.set(key, { ...entry, key, children: [], hasChildren: false, synthetic: false })
  })
  const roots = []
  for (const node of nodes.values()) {
    const slash = node.key.lastIndexOf('/')
    if (slash < 0) {
      roots.push(node)
      continue
    }
    const parentKey = node.key.slice(0, slash)
    const childOrder = order.get(node.key) ?? Number.MAX_SAFE_INTEGER
    let parent = nodes.get(parentKey)
    if (!parent) {
      // 归档中未显式包含父目录条目时补一个虚拟目录，保证树结构可逐级展开。
      // 其排序位置沿用最早后代的位置，避免虚拟目录固定排到最后。
      parent = {
        key: parentKey,
        name: `${parentKey}/`,
        is_dir: true,
        size: 0,
        compressed_size: 0,
        modified: null,
        ratio: null,
        order: childOrder,
        children: [],
        hasChildren: true,
        synthetic: true,
      }
      nodes.set(parentKey, parent)
    } else if (parent.synthetic && childOrder < parent.order) {
      parent.order = childOrder
    }
    parent.children.push(node)
    parent.hasChildren = true
  }
  const byOrder = (a, b) => (a.order ?? order.get(a.key) ?? Number.MAX_SAFE_INTEGER) - (b.order ?? order.get(b.key) ?? Number.MAX_SAFE_INTEGER)
  roots.sort(byOrder)
  for (const node of nodes.values()) node.children.sort(byOrder)
  const visible = []
  const visit = (list, depth) => {
    for (const node of list) {
      visible.push({ ...node, depth: Math.min(depth, 8) })
      if (node.is_dir && node.hasChildren && state.archiveExpanded.has(node.key)) {
        visit(node.children, depth + 1)
      }
    }
  }
  visit(roots, 0)
  return visible
}

function renderArchiveTable() {
  const entries = getVisibleEntryRows()
  const total = (state.archive?.entries || []).length
  const selectedCount = state.entrySelection.size
  const allTri = total > 0 && selectedCount === total ? 'checked' : (selectedCount > 0 ? 'indeterminate' : 'unchecked')
  const rows = entries.map((entry, idx) => {
    const name = entry.name
    const tri = treeCheckedState(entry.key, state.entryChecked, state.entryExcluded, '/')
    const selected = state.entrySelection.has(name)
    const expanded = state.archiveExpanded.has(entry.key)
    const toggle = entry.is_dir && entry.hasChildren
      ? `<button class="w-4 h-4 shrink-0 flex items-center justify-center text-muted hover:text-fg" data-action="toggle-entry-expand" data-path="${esc(entry.key)}" title="${expanded ? t('btn.collapse') : t('btn.expand')}">${icon(expanded ? 'chevron-down' : 'chevron-right', 'w-3 h-3')}</button>`
      : '<span class="w-4 h-4 shrink-0 inline-block"></span>'
    const display = baseName(entry.key) || name
    const ratio = entry.ratio != null ? `${(entry.ratio * 100).toFixed(0)}%` : '-'
    const check = entry.synthetic
      ? (tri === 'unchecked' ? '' : `<input type="checkbox" disabled ${tri === 'checked' ? 'checked' : 'data-tristate="indeterminate"'} title="${t('btn.virtualDir')}" />`)
      : triCheckbox(tri, `data-field="entry-check" data-name="${esc(name)}" title="${t('btn.entryCheck')}"`)
    return `<tr class="table-row ${selected ? 'selected' : ''}" data-row-type="entry" data-index="${idx}" data-name="${esc(name)}">
      <td class="table-cell">
        <span class="inline-flex items-center gap-1.5 max-w-full" style="padding-left:${entry.depth * 14}px" title="${esc(name)}">
          ${toggle}
          ${check}
          ${sysIconHtml(display, { isDir: entry.is_dir, byName: true }, 'w-4 h-4 shrink-0', entry.is_dir ? icon('folder', 'w-4 h-4 text-accent shrink-0') : icon('file', 'w-4 h-4 text-muted shrink-0'))}
          <span class="truncate">${esc(display)}</span>
          ${entry.encrypted ? `<span class="shrink-0 text-warning-600" title="${esc(t('common.encrypted'))}">${icon('lock', 'w-3 h-3')}</span>` : ''}
        </span>
      </td>
      <td class="table-cell text-right tabular-nums">${entry.is_dir ? '-' : formatBytes(entry.size)}</td>
      <td class="table-cell text-right tabular-nums text-muted">${entry.is_dir ? '-' : formatBytes(entry.compressed_size)}</td>
      <td class="table-cell text-right tabular-nums ${ratio !== '-' ? 'text-fg/80' : 'text-muted'}">${ratio}</td>
      <td class="table-cell text-muted">${formatDate(entry.modified)}</td>
    </tr>`
  }).join('')

  // min-w 保证窄屏（移动端）下名称列仍有足够宽度，超出部分由 #table-scroll 底部横向滚动条查看。
  return `<table class="w-full min-w-[620px] table-fixed border-collapse text-fg">
    <colgroup>
      <col /><col style="width:88px" /><col style="width:88px" /><col style="width:62px" /><col style="width:132px" />
    </colgroup>
    <thead class="sticky top-0 z-10">
      <tr>
        <th class="table-header">
          <span class="inline-flex items-center gap-2">
            ${triCheckbox(allTri, `data-field="all-entries" title="${t('btn.allEntries')}"`)}
            <button class="inline-flex items-center hover:text-fg" data-action="sort-entries" data-key="name">${t('table.name')}${sortArrow(state.sort.key === 'name', state.sort.dir)}</button>
          </span>
        </th>
        ${thSort('sort-entries', 'size', t('table.size'), state.sort, 'text-right')}
        ${thSort('sort-entries', 'compressed', t('table.compressed'), state.sort, 'text-right')}
        ${thSort('sort-entries', 'ratio', t('table.ratio'), state.sort, 'text-right')}
        ${thSort('sort-entries', 'modified', t('table.modified'), state.sort)}
      </tr>
    </thead>
    <tbody>${rows || `<tr><td colspan="5" class="py-14 text-center text-sm text-muted">${t('table.emptyArchive')}</td></tr>`}</tbody>
  </table>`
}

// ============================================================================
// 状态栏 / 进度 / Toast
// ============================================================================

function renderStatusBar() {
  const version = state.settings?.app_version || '0.1.0'
  let right = ''
  if (state.mode === 'browse') {
    const entries = state.archive?.entries || []
    let selectedBytes = 0
    for (const e of entries) if (state.entrySelection.has(e.name) && !e.is_dir) selectedBytes += e.size || 0
    right = t('status.selected', { a: state.entrySelection.size, b: entries.length, size: formatBytes(selectedBytes), theme: THEME_LABELS[state.theme] || state.theme })
  } else {
    right = t('status.sources', { a: state.sources.length, b: state.items.length, theme: THEME_LABELS[state.theme] || state.theme })
  }
  return `<footer class="h-[26px] shrink-0 flex items-center gap-3 px-3 bg-bar border-t border-line text-[11px] text-muted select-none">
    <span class="shrink-0">${t('app.name')} ${esc(version)}</span>
    <span class="w-px h-3 bg-line shrink-0"></span>
    <span id="status-text" class="truncate flex-1 ${statusTextClass(state.statusKind)}" title="${esc(state.status)}">${esc(state.status)}</span>
    <span class="shrink-0">${esc(right)}</span>
  </footer>`
}

function renderProgressHtml() {
  const task = state.task
  if (!task) return ''
  return `<div class="fixed inset-0 z-[70] flex items-center justify-center bg-black/45 backdrop-blur-[1px] p-4">
    <div class="bg-surface text-fg rounded-lg border border-line shadow-lg w-full max-w-md overflow-hidden">
      <div class="flex items-center gap-2.5 px-4 h-12 border-b border-line">
        <span class="w-4 h-4 rounded-full border-2 border-accent border-t-transparent animate-spin"></span>
        <span class="text-base font-semibold">${esc(task.title || t('common.processing'))}</span>
      </div>
      <div class="px-4 py-4 space-y-3">
        <div class="text-xs text-muted truncate" data-progress-file title="${esc(task.file || '')}">${esc(task.file || t('common.preparing'))}</div>
        <div class="h-2 rounded-full bg-hover overflow-hidden">
          <div class="h-full bg-accent rounded-full transition-all duration-200" style="width:0%" data-progress-bar></div>
        </div>
        <div class="flex items-center justify-between text-xs text-muted">
          <span data-progress-stats>0 B / 0 B</span>
          <span class="font-medium text-fg" data-progress-percent>0%</span>
        </div>
      </div>
      <div class="flex justify-end px-4 py-3 border-t border-line bg-bar">
        <button class="btn btn-secondary btn-sm" data-action="cancel-task" data-progress-cancel>${t('common.cancelTask')}</button>
      </div>
    </div>
  </div>`
}

export function renderApp() {
  const prevScroll = document.getElementById('table-scroll')
  const prevTop = prevScroll?.scrollTop || 0
  const prevLeft = prevScroll?.scrollLeft || 0
  const prevSideScrolls = Object.fromEntries(
    [...document.querySelectorAll('aside [data-sidebar-scroll]')]
      .map((el) => [el.dataset.sidebarScroll, el.scrollTop])
  )

  const table = state.mode === 'browse' ? renderArchiveTable() : renderFilesTable()
  const html = `<div class="h-screen w-screen flex flex-col overflow-hidden bg-base text-fg">
    ${renderMenuBar()}
    ${renderToolbar()}
    <div class="flex-1 min-h-0 flex flex-col md:flex-row overflow-hidden">
      ${renderSidebar()}
      <main class="order-1 md:order-none flex-1 min-w-0 flex flex-col overflow-hidden">
        ${renderPathBar()}
        <div id="table-scroll" class="flex-1 min-h-0 overflow-auto bg-surface">
          <div class="min-w-full">${table}</div>
        </div>
      </main>
    </div>
    ${renderStatusBar()}
    <div id="dialog-root">${renderDialogHtml()}</div>
    <div id="progress-root">${renderProgressHtml()}</div>
    <div id="toast-root" class="fixed top-12 right-4 z-[90] pointer-events-none"></div>
  </div>`

  const app = document.getElementById('app')
  app.innerHTML = html

  const nextScroll = document.getElementById('table-scroll')
  if (nextScroll) {
    nextScroll.scrollTop = prevTop
    nextScroll.scrollLeft = prevLeft
  }
  for (const [id, top] of Object.entries(prevSideScrolls)) {
    const el = app.querySelector(`aside [data-sidebar-scroll="${id}"]`)
    if (el) el.scrollTop = top
  }
  renderToastDom()
  updateTaskDom()
  applyIndeterminate(app)
}

function applyIndeterminate(root) {
  for (const el of root.querySelectorAll('input[type=checkbox][data-tristate=indeterminate]')) {
    el.indeterminate = true
  }
}

export function renderDialogOnly() {
  const root = document.getElementById('dialog-root')
  if (root) root.innerHTML = renderDialogHtml()
}

export function renderTableOnly() {
  // 局部更新表格与状态栏，减少重绘（用于选择/排序等高频交互）。
  const table = state.mode === 'browse' ? renderArchiveTable() : renderFilesTable()
  const scroller = document.getElementById('table-scroll')
  if (scroller) {
    const top = scroller.scrollTop
    scroller.innerHTML = `<div class="min-w-full">${table}</div>`
    applyIndeterminate(scroller)
    scroller.scrollTop = top
  }
  const status = document.getElementById('status-text')
  if (status) {
    status.textContent = state.status
    status.className = `truncate flex-1 ${statusTextClass(state.statusKind)}`
    status.title = state.status
  }
}
