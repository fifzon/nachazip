//! 文件浏览器 / 归档浏览 / 选择 / 压缩源 / 最近打开。

import { api } from './api.js'
import {
  state, showToast, setStatus, addRecent, removeRecent as removeRecentState, loadRecents,
  baseName, dirName, isArchiveName, samePath, treeCheckedState, setFileSource,
  setEntryChecked, syncEntrySelection, syncFileSources,
} from './state.js'
import { addSources, blockIfBusy, rerender, defaultStartFolder } from './runtime.js'
import { getVisibleFileRows, getVisibleEntryRows, syncToolbarState } from './render.js'
import { t } from './i18n.js'

const ARCHIVE_FILTERS = ['zip', '7z', 'rar', 'iso', 'tar', 'gz', 'tgz', 'bz2', 'tbz2', 'xz', 'txz']

// ============================================================================
// 初始化与目录浏览
// ============================================================================

export async function initBrowser() {
  state.recents = loadRecents()
  const res = await api.listRoots()
  if (res.ok && Array.isArray(res.data)) state.roots = res.data

  let start = state.settings?.default_folder
  if (!start) {
    const home = state.roots.find((r) => r.label === '主目录')
    start = home?.path || state.settings?.resolved_default_folder || state.roots[0]?.path || ''
  }
  if (start) {
    await navigate(start)
  } else {
    setStatus(t('browser.readyNoDirs'), 'muted')
    rerender()
  }
}

export async function navigate(path) {
  const target = String(path || '').trim()
  if (!target) {
    showToast(t('browser.emptyPath'), 'warning', 2500)
    return false
  }
  const res = await api.readDir(target)
  if (!res.ok) {
    showToast(res.error || t('browser.readDirFailed', { path: target }), 'error', 4200)
    setStatus(t('browser.readDirStatus'), 'error')
    rerender()
    return false
  }
  state.mode = 'files'
  state.cwd = target
  state.pathEditing = false
  state.pathDraft = ''
  state.items = Array.isArray(res.data) ? res.data : []
  state.fileSelection = new Set()
  state.lastFileIndex = null
  state.archive = null
  state.archivePath = null
  state.entrySelection = new Set()
  state.entryChecked = new Set()
  state.entryExcluded = new Set()
  state.lastEntryIndex = null
  state.fileExpanded = new Set()
  state.fileChildren = {}
  state.fileLoading = new Set()
  setStatus(t('browser.folderStatus', { path: target, n: state.items.length }), 'info')
  rerender()
  // 右侧路径变化时展开左侧文件夹树中对应的目录链（异步加载各级子目录）。
  revealTreePath(target)
  return true
}

/** 在已知树节点中查找与 path 同一目录的规范路径，避免大小写/斜杠差异导致匹配失败。 */
function canonicalTreePath(path) {
  const candidates = [
    ...state.roots.map((r) => r.path),
    ...Object.keys(state.treeChildren),
  ]
  return candidates.find((p) => samePath(p, path)) || path
}

/**
 * 展开文件夹树中通往 `path` 的完整目录链并按需加载子目录。
 * 从最顶层逐级向下加载，保证下级目录出现在树中后能继续展开。
 * 右侧路径变化时只保留该目录链展开，其余目录一律收起。
 */
export async function revealTreePath(path) {
  const target = String(path || '').trim()
  if (!target) return
  const chain = []
  let cur = target.replace(/[\\/]+$/, '') || target
  const seen = new Set()
  while (cur && !seen.has(cur.toLowerCase())) {
    seen.add(cur.toLowerCase())
    chain.unshift(cur)
    const parent = dirName(cur)
    if (!parent || samePath(parent, cur)) break
    cur = parent
  }
  const keys = chain.map((raw) => canonicalTreePath(raw))
  // 重置展开集合：仅保留通往目标路径的目录链，其他目录全部收起。
  state.treeExpanded = new Set(keys)
  for (const key of keys) {
    if (!state.treeChildren[key] && !state.treeLoading.has(key)) {
      state.treeLoading.add(key)
      rerender()
      const res = await api.readDir(key)
      state.treeLoading.delete(key)
      state.treeChildren[key] = res.ok && Array.isArray(res.data)
        ? res.data.filter((item) => item.is_dir)
        : []
    }
  }
  rerender()
}

export async function refreshCurrent() {
  if (state.mode === 'browse' && state.archivePath) {
    await loadArchive(state.archivePath, { preserveSelection: true })
  } else if (state.cwd) {
    state.fileChildren = {}
    state.fileLoading = new Set()
    await navigate(state.cwd)
  } else {
    await showRootsView()
  }
}

/** 显示磁盘/根目录列表（与侧边栏文件夹树的顶层一致）。 */
export async function showRootsView() {
  const res = await api.listRoots()
  if (res.ok && Array.isArray(res.data)) state.roots = res.data
  state.mode = 'files'
  state.cwd = ''
  state.pathEditing = false
  state.pathDraft = ''
  state.items = state.roots.map((r) => ({
    path: r.path,
    name: r.label || baseName(r.path) || r.path,
    is_dir: true,
    size: 0,
    modified: null,
  }))
  state.fileSelection = new Set()
  state.lastFileIndex = null
  state.archive = null
  state.archivePath = null
  state.entrySelection = new Set()
  state.entryChecked = new Set()
  state.entryExcluded = new Set()
  state.lastEntryIndex = null
  state.fileExpanded = new Set()
  state.fileChildren = {}
  state.fileLoading = new Set()
  // 右侧显示根目录时，左侧文件夹树的全部目录一律收起。
  state.treeExpanded = new Set()
  setStatus(t('browser.disksStatus', { n: state.items.length }), 'info')
  rerender()
}

export async function goUp() {
  if (blockIfBusy()) return
  if (state.mode === 'browse') {
    if (state.archivePath) await navigate(dirName(state.archivePath))
    return
  }
  if (!state.cwd) return
  const parent = dirName(state.cwd)
  if (!parent || samePath(parent, state.cwd)) {
    await showRootsView()
    return
  }
  await navigate(parent)
}

export function startPathEdit() {
  if (state.pathEditing) return
  state.pathEditing = true
  state.pathDraft = state.cwd
  rerender()
  setTimeout(() => {
    const input = document.getElementById('path-input')
    if (input) { input.focus(); input.select() }
  }, 0)
}

export function cancelPathEdit() {
  state.pathEditing = false
  state.pathDraft = ''
  rerender()
}

export async function navigatePathCrumb(path) {
  if (blockIfBusy()) return
  if (!path) await showRootsView()
  else await navigate(path)
}


export async function openDefaultFolder() {
  if (blockIfBusy()) return
  await navigate(defaultStartFolder())
}

export async function backToFiles() {
  if (blockIfBusy()) return
  const target = state.archivePath ? dirName(state.archivePath) : state.cwd
  if (target) await navigate(target)
  else rerender()
}

// ============================================================================
// 归档打开 / 刷新
// ============================================================================

export async function loadArchive(path, opts = {}) {
  const target = String(path || '').trim()
  if (!target) return false
  setStatus(t('browser.readingArchive', { name: baseName(target) }), 'info')
  const previousSelection = state.entrySelection
  const res = await api.listArchive(target, opts.password || null)
  if (!res.ok || !res.data) {
    if (!opts.silent) showToast(t('browser.openFailed', { error: res.error || t('common.unknown') }), 'error', 5200)
    setStatus(t('browser.openFailedStatus'), 'error')
    rerender()
    return false
  }
  const data = res.data
  const sameArchive = state.archivePath && samePath(state.archivePath, target)
  state.mode = 'browse'
  state.archive = data
  state.archivePath = target
  state.lastEntryIndex = null
  if (!sameArchive) {
    state.sort = { key: 'name', dir: 1 }
    state.archivePassword = opts.password || ''
    state.archiveExpanded = new Set()
  } else if (opts.password) {
    state.archivePassword = opts.password
  }
  state.entryChecked = new Set()
  state.entryExcluded = new Set()
  if (opts.preserveSelection && sameArchive) {
    // 保留勾选的顶层条目（去掉已被父级覆盖的下级）。
    const names = new Set((data.entries || []).map((e) => e.name))
    const kept = [...previousSelection].filter((name) => names.has(name))
    for (const name of kept) {
      if (kept.some((other) => other !== name && name.startsWith(`${other.replace(/\/+$/, '')}/`))) continue
      state.entryChecked.add(name)
    }
  }
  syncEntrySelection()
  addRecent(target)
  setStatus(t('browser.opened', { name: baseName(target), n: (data.entries || []).length }), 'info')
  rerender()
  return true
}

export async function openArchiveDialog() {
  if (blockIfBusy()) return
  const res = await api.openFileDialog(t('browser.openArchiveDialog'), ARCHIVE_FILTERS, false, state.cwd || '')
  if (!res.ok) {
    showToast(res.error || t('browser.openFileDialogFailed'), 'error', 4000)
    return
  }
  const files = res.data || []
  if (files.length) await loadArchive(files[0])
}

export async function openRecent(path) {
  if (blockIfBusy()) return
  await loadArchive(path)
}

export function removeRecent(path) {
  removeRecentState(path)
  rerender()
}

// ============================================================================
// 侧边栏：树 / 折叠 / 压缩源
// ============================================================================

export async function toggleTree(path) {
  if (state.treeExpanded.has(path)) {
    state.treeExpanded.delete(path)
    rerender()
    return
  }
  state.treeExpanded.add(path)
  if (!state.treeChildren[path] && !state.treeLoading.has(path)) {
    state.treeLoading.add(path)
    rerender()
    const res = await api.readDir(path)
    state.treeLoading.delete(path)
    if (res.ok && Array.isArray(res.data)) {
      state.treeChildren[path] = res.data.filter((item) => item.is_dir)
    } else {
      state.treeChildren[path] = []
      if (!res.ok) showToast(res.error || t('browser.expandFailed'), 'error', 3000)
    }
  }
  rerender()
}

export function toggleSidebar(section) {
  state.sidebarFold[section] = !state.sidebarFold[section]
  rerender()
}

export async function toggleFileTreeExpand(path) {
  if (!path) return
  if (state.fileExpanded.has(path)) {
    state.fileExpanded.delete(path)
    rerender()
    return
  }
  state.fileExpanded.add(path)
  if (!state.fileChildren[path] && !state.fileLoading.has(path)) {
    state.fileLoading.add(path)
    rerender()
    const res = await api.readDir(path)
    state.fileLoading.delete(path)
    state.fileChildren[path] = res.ok && Array.isArray(res.data) ? res.data : []
    if (!res.ok) showToast(res.error || t('browser.expandFailed'), 'error', 3000)
  }
  rerender()
}

export function toggleFileSourceChecked(path, on) {
  if (!path) return
  setFileSource(path, on)
  rerender()
}

export function toggleEntryChecked(name, on) {
  if (!name) return
  setEntryChecked(name, on)
  rerender()
}

export async function handleTreeNavigate(path) {
  if (blockIfBusy()) return
  await navigate(path)
}

export function sortFiles(key) {
  if (state.fileSort.key === key) state.fileSort.dir *= -1
  else state.fileSort = { key, dir: key === 'name' ? 1 : -1 }
  rerender()
}

export function sortEntries(key) {
  if (state.sort.key === key) state.sort.dir *= -1
  else state.sort = { key, dir: key === 'name' ? 1 : -1 }
  rerender()
}

export function toggleAllVisibleSources(checked) {
  const rows = getVisibleFileRows()
  if (checked) {
    // 只勾选顶层可见项，其下级由级联规则自动视为选中。
    for (const { item, depth } of rows) {
      if (depth === 0) setFileSource(item.path, true)
    }
    setStatus(t('browser.addedToSources', { n: rows.length }), 'info')
  } else {
    for (const { item } of rows) {
      if (treeCheckedState(item.path, state.fileChecked, state.fileExcluded, '\\') !== 'unchecked') {
        setFileSource(item.path, false)
      }
    }
    setStatus(t('browser.removedVisibleSources'), 'muted')
  }
  rerender()
}

export function removeSource(path) {
  setFileSource(path, false)
  setStatus(t('browser.removedSource', { name: baseName(path) }), 'muted')
  rerender()
}

export function clearSources() {
  if (!state.sources.length) {
    showToast(t('browser.sourcesEmpty'), 'info', 1800)
    return
  }
  state.fileChecked.clear()
  state.fileExcluded.clear()
  syncFileSources()
  setStatus(t('browser.sourcesCleared'), 'info')
  rerender()
}

export async function addFilesDialog() {
  if (blockIfBusy()) return
  const res = await api.openFileDialog(t('browser.selectFiles'), null, true, state.cwd || defaultStartFolder())
  if (!res.ok) {
    showToast(res.error || t('browser.openFileDialogFailed'), 'error', 4000)
    return
  }
  const files = res.data || []
  if (!files.length) return
  const added = addSources(files)
  setStatus(t('browser.addedSources', { added, total: state.sources.length }), 'info')
  rerender()
}

export async function addFolderDialog() {
  if (blockIfBusy()) return
  const res = await api.openFolderDialog(t('browser.selectFolder'), state.cwd || defaultStartFolder())
  if (!res.ok) {
    showToast(res.error || t('browser.openFolderDialogFailed'), 'error', 4000)
    return
  }
  if (!res.data) return
  const added = addSources([res.data])
  setStatus(t('browser.addedSources', { added, total: state.sources.length }), 'info')
  rerender()
}

export async function revealSource(path) {
  if (blockIfBusy()) return
  const parent = dirName(path)
  if (!parent) return
  const ok = await navigate(parent)
  if (!ok) return
  state.fileSelection = new Set([path])
  const list = getVisibleFileRows()
  state.lastFileIndex = list.findIndex(({ item }) => samePath(item.path, path))
  rerender()
}

// ============================================================================
// 选择
// ============================================================================

function syncFileSelectionDom() {
  const list = getVisibleFileRows()
  for (const row of document.querySelectorAll('tr[data-row-type=file]')) {
    const entry = list[Number(row.dataset.index)]
    if (entry) row.classList.toggle('selected', state.fileSelection.has(entry.item.path))
  }
  syncToolbarState()
  // 不重建 DOM，保证连续两次点击落在同一行上，浏览器才能触发 dblclick。
}

function syncEntrySelectionDom() {
  for (const row of document.querySelectorAll('tr[data-row-type=entry]')) {
    const name = row.dataset.name
    const tri = treeCheckedState(name, state.entryChecked, state.entryExcluded, '/')
    row.classList.toggle('selected', state.entrySelection.has(name))
    const cb = row.querySelector('input[data-field=entry-check]')
    if (cb) {
      cb.checked = tri === 'checked'
      cb.indeterminate = tri === 'indeterminate'
    }
  }
  syncToolbarState()
}

/** 由一行选中的扁平名称集合回写树勾选状态。 */
function applyEntrySelectionSet(names) {
  state.entryChecked = new Set()
  state.entryExcluded = new Set()
  const list = [...names]
  for (const name of list) {
    const prefix = `${String(name).replace(/\/+$/, '')}/`
    if (list.some((other) => other !== name && name.startsWith(prefix))) continue
    state.entryChecked.add(name)
  }
  syncEntrySelection()
}

export function selectFileRow(index, e) {
  const list = getVisibleFileRows()
  const { item } = list[index] || {}
  if (!item) return
  if (e.shiftKey && state.lastFileIndex != null) {
    const start = Math.min(state.lastFileIndex, index)
    const end = Math.max(state.lastFileIndex, index)
    state.fileSelection = new Set()
    for (let i = start; i <= end; i++) state.fileSelection.add(list[i].item.path)
  } else if (e.ctrlKey || e.metaKey || e.altKey) {
    if (state.fileSelection.has(item.path)) state.fileSelection.delete(item.path)
    else state.fileSelection.add(item.path)
    state.lastFileIndex = index
  } else if (state.fileSelection.size === 1 && state.fileSelection.has(item.path)) {
    state.fileSelection.clear()
    state.lastFileIndex = index
  } else {
    state.fileSelection = new Set([item.path])
    state.lastFileIndex = index
  }
  setStatus(t('browser.selectedFiles', { n: state.fileSelection.size }), 'muted')
  syncFileSelectionDom()
}

export async function dblclickFileRow(index) {
  if (blockIfBusy()) return
  const list = getVisibleFileRows()
  const { item } = list[index] || {}
  if (!item) return
  if (item.is_dir) {
    await navigate(item.path)
  } else if (isArchiveName(item.name)) {
    await loadArchive(item.path)
  } else {
    showToast(t('extract.noArchiveFormat'), 'warning', 2800)
  }
}

export function toggleEntryExpand(path) {
  if (!path) return
  if (state.archiveExpanded.has(path)) state.archiveExpanded.delete(path)
  else state.archiveExpanded.add(path)
  rerender()
}

export function selectEntryRow(index, e) {
  const list = getVisibleEntryRows()
  const entry = list[index]
  if (!entry) return
  const name = entry.name
  if (e.shiftKey && state.lastEntryIndex != null) {
    const start = Math.min(state.lastEntryIndex, index)
    const end = Math.max(state.lastEntryIndex, index)
    state.entrySelection = new Set()
    for (let i = start; i <= end; i++) state.entrySelection.add(list[i].name)
  } else if (e.ctrlKey || e.metaKey || e.altKey) {
    if (state.entrySelection.has(name)) state.entrySelection.delete(name)
    else state.entrySelection.add(name)
    state.lastEntryIndex = index
  } else if (state.entrySelection.size === 1 && state.entrySelection.has(name)) {
    state.entrySelection.clear()
    state.lastEntryIndex = index
  } else {
    state.entrySelection = new Set([name])
    state.lastEntryIndex = index
  }
  setStatus(t('browser.selectedEntries', { n: state.entrySelection.size }), 'muted')
  applyEntrySelectionSet(state.entrySelection)
  syncEntrySelectionDom()
}

export function toggleAllEntries(checked) {
  if (checked) {
    state.entryChecked = new Set((state.archive?.entries || []).map((e) => e.name))
    state.entryExcluded = new Set()
    syncEntrySelection()
  } else {
    state.entryChecked = new Set()
    state.entryExcluded = new Set()
    syncEntrySelection()
  }
  state.lastEntryIndex = null
  setStatus(t('browser.selectedEntries', { n: state.entrySelection.size }), 'muted')
  rerender()
}

export function selectAll() {
  if (state.mode === 'browse') {
    toggleAllEntries(true)
    setStatus(t('browser.allEntriesSelected', { n: state.entrySelection.size }), 'info')
    return
  }
  const rows = getVisibleFileRows()
  for (const { item, depth } of rows) if (depth === 0) setFileSource(item.path, true)
  setStatus(t('browser.allFilesSelected', { n: rows.length }), 'info')
  rerender()
}

export function clearArchiveSelection() {
  state.entryChecked.clear()
  state.entryExcluded.clear()
  state.entrySelection.clear()
  state.lastEntryIndex = null
  rerender()
}

export function removeSelectedSources() {
  if (!state.fileSelection.size) return
  const before = state.sources.length
  for (const path of state.fileSelection) setFileSource(path, false)
  const removed = before - state.sources.length
  if (removed) setStatus(t('browser.removedSources', { n: removed }), 'muted')
  rerender()
}
