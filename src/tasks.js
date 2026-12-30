//! 任务执行与操作对话框：压缩 / 打包 / 解压 / 删除 / 校验 / 修复 / YAML 打包。

import { api } from './api.js'
import {
  state, showToast, setStatus, baseName, dirName, joinPath, stripLastExt, samePath,
  defaultExtractDest, filtersForFormat, newCompressDraft, setFileSource, isArchiveName, commonParent,
} from './state.js'
import {
  blockIfBusy, rerender, openDialog, refreshDialog, currentExtractTarget, canRepairTarget, looksLikePasswordError,
} from './runtime.js'
import { loadArchive, toggleEntryExpand } from './browser.js'
import { t, localizeError } from './i18n.js'

// ============================================================================
// 进度任务
// ============================================================================

export async function startTask(kind, title, run) {
  if (blockIfBusy()) return { ok: false, data: null, error: t('task.busy') }
  state.dialog = null
  state.menuOpen = null
  state.task = {
    taskId: null,
    kind,
    title,
    file: t('common.preparing'),
    processed: 0,
    total: 0,
    cancelling: false,
  }
  state.status = t('task.running', { title })
  state.statusKind = 'info'
  rerender()

  let res
  try {
    res = await run()
  } catch (e) {
    res = { ok: false, data: null, error: (e && e.message) || String(e) }
  }
  // 正常情况下 task-finished 事件先到达；这里兜底清理，避免进度层残留。
  state.task = null
  rerender()
  return res
}

export function reportResult(res, successFallback, failPrefix) {
  if (res && res.ok) {
    const msg = typeof res.data === 'string' && res.data ? res.data : successFallback
    setStatus(msg, 'success')
    showToast(msg, 'success', 4200)
    return true
  }
  const raw = (res && res.error) || t('task.unknown')
  const cancelled = /取消|cancel/i.test(raw)
  if (cancelled) {
    setStatus(t('task.canceled'), 'warning')
    showToast(t('task.canceled'), 'warning', 3600)
  } else {
    const msg = `${failPrefix}: ${raw}`
    setStatus(t('task.failedSuffix', { prefix: failPrefix }), 'error')
    showToast(msg, 'error', 5600)
  }
  return false
}

export async function cancelTask() {
  if (!state.task || state.task.cancelling) return
  state.task.cancelling = true
  setStatus(t('common.cancelling'), 'warning')
  rerender()
  const res = await api.cancelTask()
  if (!res.ok) showToast(res.error || t('task.cancelFailed'), 'error', 3200)
}

// ============================================================================
// 压缩 / 打包
// ============================================================================

export function openCompressDialog(opts = {}) {
  if (blockIfBusy()) return
  const bundle = !!opts.bundle
  if (!state.sources.length) {
    showToast(bundle ? t('compress.noSourcesBundle') : t('compress.noSources'), 'warning', 3000)
    return
  }
  setStatus(bundle ? t('compress.bundleSettings') : t('compress.settings'), 'info')
  const draft = newCompressDraft(state.sources, bundle)
  openDialog(draft)
  loadCompressStats(draft)
}

/// 异步统计压缩源的文件数量与总大小，完成后刷新对话框信息栏。
async function loadCompressStats(draft) {
  const res = await api.sourceStats([...draft.sources])
  const d = state.dialog
  if (!d || d.type !== 'compress' || d !== draft) return
  if (res.ok && res.data) {
    d.stats = { fileCount: res.data.file_count, totalBytes: res.data.total_bytes }
  } else {
    d.statsError = true
  }
  refreshDialog()
}

export function updateCompressField(field, value) {
  const d = state.dialog
  if (!d || d.type !== 'compress') return
  if (field === 'format') {
    const oldFormat = d.format
    d.format = value
    if (!d.outputCustom) {
      const oldSuffix = `.${oldFormat}`
      if (d.output.toLowerCase().endsWith(oldSuffix.toLowerCase())) {
        d.output = d.output.slice(0, -oldSuffix.length) + `.${value}`
      } else {
        const folder = dirName(d.output)
        const stem = stripLastExt(baseName(d.output))
        d.output = joinPath(folder, `${stem}.${value}`)
      }
    }
    refreshDialog()
    return
  }
  if (field === 'output') {
    d.output = value
    d.outputCustom = true
    return
  }
  if (field === 'password') d.password = value
  if (field === 'split') d.split = value
}

export function setCompressLevel(level) {
  const d = state.dialog
  if (!d || d.type !== 'compress') return
  d.level = Math.max(1, Math.min(9, Number(level) || 1))
  refreshDialog()
}

export async function browseCompressOutput() {
  const d = state.dialog
  if (!d || d.type !== 'compress') return
  const res = await api.saveFileDialog(
    d.bundle ? t('compress.browseOutputBundle') : t('compress.browseOutput'),
    baseName(d.output) || `archive.${d.format}`,
    filtersForFormat(d.format),
    dirName(d.output) || undefined,
  )
  if (!res.ok) {
    showToast(res.error || t('browser.openFileDialogFailed'), 'error', 3600)
    return
  }
  if (res.data) {
    d.output = res.data
    d.outputCustom = true
    setStatus(t('compress.browseOutput'), 'info')
    refreshDialog()
  }
}

export async function confirmCompress() {
  const d = state.dialog
  if (!d || d.type !== 'compress') return
  if (!d.sources.length) {
    showToast(t('compress.noSelectedSources'), 'warning', 2800)
    return
  }
  const output = String(d.output || '').trim()
  if (!output) {
    showToast(t('compress.emptyOutput'), 'warning', 2800)
    return
  }
  if (!d.bundle) {
    const splitText = String(d.split || '').trim()
    if (splitText) {
      const size = Number(splitText)
      if (!Number.isFinite(size) || size <= 0) {
        showToast(t('compress.badSplit'), 'warning', 3200)
        return
      }
    }
  }
  const snapshot = {
    bundle: !!d.bundle,
    sources: [...d.sources],
    format: d.format,
    level: Number(d.level) || 1,
    password: d.password || '',
    split: String(d.split || '').trim(),
    output,
  }
  const exists = await api.pathExists(output)
  if (exists.ok && exists.data) {
    openDialog({
      type: 'confirm',
      title: snapshot.bundle ? t('compress.overwriteTitle') : t('compress.overwriteConfirm'),
      message: t('compress.overwriteMsg', { output }),
      confirmLabel: snapshot.bundle ? t('btn.continueBundle') : t('btn.continueCompress'),
      danger: true,
      action: () => runCompress(snapshot),
    })
    return
  }
  await runCompress(snapshot)
}

async function runCompress(d) {
  const args = {
    sources: d.sources,
    output: d.output,
    format: d.format,
    level: d.level,
  }
  let res
  if (d.bundle) {
    res = await startTask('bundle', t('task.bundle'), () => api.bundleArchive(args))
  } else {
    if (d.password) args.password = d.password
    if (d.split) args.splitSizeMb = Number(d.split)
    res = await startTask('compress', t('task.compress'), () => api.compressArchive(args))
  }
  const ok = reportResult(res, d.bundle ? t('compress.doneBundle') : t('compress.done'), d.bundle ? t('compress.failedBundle') : t('compress.failed'))
  if (ok) {
    const successMsg = typeof res.data === 'string' && res.data ? res.data : (d.bundle ? t('compress.doneBundle') : t('compress.done'))
    if (state.mode === 'files' && state.cwd && samePath(dirName(d.output), state.cwd)) {
      await loadDirSilently(state.cwd)
    }
    setStatus(`${successMsg}: ${d.output}`, 'success')
  }
}

async function loadDirSilently(path) {
  const res = await api.readDir(path)
  if (res.ok && Array.isArray(res.data)) {
    state.items = res.data
    state.fileSelection = new Set()
    state.lastFileIndex = null
    rerender()
  }
}

// ============================================================================
// YAML 打包配置
// ============================================================================

export async function openBundleYamlDialog() {
  if (blockIfBusy()) return
  const res = await api.openFileDialog(t('yaml.selectConfig'), ['yml', 'yaml'], false, state.cwd || '')
  if (!res.ok) {
    showToast(res.error || t('browser.openFileDialogFailed'), 'error', 3600)
    return
  }
  const files = res.data || []
  if (!files.length) return
  setStatus(t('yaml.selected', { path: baseName(files[0]) }), 'info')
  openDialog({ type: 'bundle-yaml', path: files[0] })
}

export async function confirmBundleYaml() {
  const d = state.dialog
  if (!d || d.type !== 'bundle-yaml') return
  const path = d.path
  state.dialog = null
  const res = await startTask('bundle', t('yaml.running'), () => api.bundleFromYaml(path))
  reportResult(res, t('compress.doneBundle'), t('yaml.failed'))
}

/** YAML 单引号转义（内部单引号翻倍）。 */
function yamlQuote(value) {
  return `'${String(value).replace(/'/g, "''")}'`
}

/**
 * 由压缩文件列表生成与后端 BundleConfig 兼容的 YAML 文本。
 * 返回 { text, defaultName }：defaultName 为保存对话框建议的文件名。
 */
function buildBundleYaml(sources) {
  const settings = state.settings || {}
  const format = settings.default_format || 'zip'
  const level = Math.max(0, Math.min(9, Number(settings.default_level ?? 6)))
  const first = sources[0] || ''
  const folder = sources.length > 1 ? commonParent(sources) : (dirName(first) || state.cwd || '')
  const base = sources.length > 1 ? 'bundle' : (stripLastExt(baseName(first)) || 'bundle')
  const output = joinPath(folder, `${base}.${format}`)
  const lines = [
    `output: ${yamlQuote(output)}`,
    `format: ${format}`,
    `compression_level: ${level}`,
    'sources:',
  ]
  for (const p of sources) lines.push(`  - path: ${yamlQuote(p)}`)
  return { text: `${lines.join('\n')}\n`, defaultName: `${base}.yml` }
}

/** 导出当前压缩文件列表为 YAML 打包配置文件。 */
export async function exportBundleYaml() {
  if (blockIfBusy()) return
  if (!state.sources.length) {
    showToast(t('yaml.noSources'), 'warning', 3200)
    return
  }
  const { text, defaultName } = buildBundleYaml(state.sources)
  const res = await api.saveFileDialog(t('yaml.exportTitle'), defaultName, ['yml', 'yaml'], state.cwd || undefined)
  if (!res.ok) {
    showToast(res.error || t('browser.openFileDialogFailed'), 'error', 3600)
    return
  }
  if (!res.data) return
  const writeRes = await api.writeTextFile(res.data, text)
  if (!writeRes.ok) {
    showToast(writeRes.error || t('yaml.exportFailed'), 'error', 3600)
    return
  }
  setStatus(t('yaml.exported', { path: baseName(res.data) }), 'info')
  showToast(t('yaml.exportedToast', { path: res.data }), 'success', 3200)
}

// ============================================================================
// 解压
// ============================================================================

/** 解压入口：打开解压设置框；加密归档在框内直接显示密码输入框。 */
export function extractAction() {
  if (blockIfBusy()) return
  const target = currentExtractTarget()
  if (!target) {
    showToast(t('extract.needTarget'), 'warning', 3200)
    return
  }
  openExtractDialog()
}

export async function openExtractDialog(opts = {}) {
  if (blockIfBusy()) return
  const target = opts.target || currentExtractTarget()
  if (!target) {
    showToast(t('extract.needTarget'), 'warning', 3200)
    return
  }
  const sameArchive = state.mode === 'browse' && state.archivePath && samePath(state.archivePath, target)
  const selected = sameArchive ? [...state.entrySelection] : []
  // 加密探测：浏览中的归档直接用已有结果；其他目标轻量探测后端（仅读元数据）。
  let encrypted = sameArchive ? !!state.archive?.is_encrypted : false
  if (!sameArchive) {
    const res = await api.archiveIsEncrypted(target)
    encrypted = res.ok ? !!res.data : false
  }
  if (blockIfBusy()) return
  setStatus(selected.length ? t('extract.settingsSelected', { n: selected.length }) : t('extract.settings'), 'info')
  openDialog({
    type: 'extract',
    target,
    dest: defaultExtractDest(target),
    selected,
    encrypted,
    // 复用当前浏览归档此前输入过的密码；加密归档在解压框内直接显示密码输入框。
    password: sameArchive ? (state.archivePassword || '') : '',
  })
}

export function updateExtractField(field, value) {
  const d = state.dialog
  if (!d || d.type !== 'extract') return
  if (field === 'dest') d.dest = value
  else if (field === 'password') d.password = value
}

export async function browseExtractDest() {
  const d = state.dialog
  if (!d || d.type !== 'extract') return
  const start = d.dest ? dirName(d.dest) : dirName(d.target)
  const res = await api.openFolderDialog(t('extract.selectDest'), start || undefined)
  if (!res.ok) {
    showToast(res.error || t('browser.openFolderDialogFailed'), 'error', 3600)
    return
  }
  if (res.data) {
    d.dest = res.data
    refreshDialog()
  }
}

export async function confirmExtract() {
  const d = state.dialog
  if (!d || d.type !== 'extract') return
  const dest = String(d.dest || '').trim()
  if (!dest) {
    showToast(t('extract.noDest'), 'warning', 2800)
    return
  }
  const selected = d.selected && d.selected.length ? [...d.selected] : []
  const conflictRes = await api.checkExtractConflicts(d.target, dest, selected.length ? selected : null)
  const conflicts = conflictRes.ok ? Number(conflictRes.data || 0) : 0
  // 密码来自解压框内的输入（加密归档才显示）；未填时留空，解压失败会弹密码框重试。
  const pending = {
    target: d.target,
    dest,
    password: String(d.password || ''),
    selected,
  }
  if (conflicts > 0) {
    openDialog({
      type: 'overwrite',
      conflicts,
      policy: 'overwrite',
      pending,
      prev: d,
    })
    return
  }
  await runExtract(pending, 'overwrite')
}

export function setOverwritePolicy(policy) {
  const d = state.dialog
  if (d && d.type === 'overwrite') d.policy = policy
}

export async function confirmOverwrite() {
  const d = state.dialog
  if (!d || d.type !== 'overwrite') return
  const pending = { ...d.pending }
  const policy = d.policy || 'overwrite'
  await runExtract(pending, policy)
}

async function runExtract(pending, policy) {
  const args = {
    archive: pending.target,
    dest: pending.dest,
    password: pending.password || null,
    policy,
    selected: pending.selected.length ? pending.selected : null,
  }
  const res = await startTask('extract', t('task.extract'), () => api.extractArchive(args))
  if (res.ok) {
    // 记住本次使用的密码，供同一归档后续解压复用。
    if (pending.password && state.mode === 'browse' && state.archivePath && samePath(state.archivePath, pending.target)) {
      state.archivePassword = pending.password
    }
    const msg = t('extract.done', { dest: pending.dest })
    setStatus(msg, 'success')
    showToast(msg, 'success', 4600)
    return
  }
  if (looksLikePasswordError(res.error)) {
    // 解压时后端提示需要密码或密码错误：弹出密码框后带密码重试。
    openPasswordDialog(
      t('common.inputPassword'),
      t('extract.passwordHint', { target: baseName(pending.target), error: localizeError(res.error || '') }),
      (pw) => {
        if (!pw) return
        // 目标即当前浏览归档时记住密码，供后续解压复用。
        if (state.mode === 'browse' && state.archivePath && samePath(state.archivePath, pending.target)) {
          state.archivePassword = pw
        }
        runExtract({ ...pending, password: pw }, policy)
      },
    )
    return
  }
  reportResult(res, t('common.ok'), t('extract.failed'))
}

// ============================================================================
// 嵌套归档预览
// ============================================================================

/** 双击归档条目行：目录展开/折叠，压缩包条目弹出嵌套归档文件树预览。 */
export async function dblclickEntryRow(name) {
  if (blockIfBusy()) return
  const entryName = String(name || '')
  if (!entryName || state.mode !== 'browse' || !state.archivePath) return
  const entry = (state.archive?.entries || []).find((e) => e.name === entryName)
  if (!entry) return
  if (entry.is_dir) {
    // 展开状态以去尾斜杠的 key 存储（与 toggle-entry-expand 按钮一致）。
    toggleEntryExpand(entryName.replace(/\/+$/, ''))
    return
  }
  if (!isArchiveName(baseName(entryName))) {
    showToast(t('extract.noArchiveFormat'), 'warning', 2800)
    return
  }
  await openNestedPreview(entryName, '')
}

async function openNestedPreview(entryName, nestedPassword) {
  const res = await api.listNestedArchive(
    state.archivePath,
    entryName,
    state.archivePassword || null,
    nestedPassword || null,
  )
  if (!res.ok || !res.data) {
    if (looksLikePasswordError(res.error) && !nestedPassword) {
      // 内层归档已加密：弹出密码输入框，输入后重试。
      openPasswordDialog(
        t('nested.needPassword'),
        t('nested.passwordHint', { name: baseName(entryName), error: localizeError(res.error || '') }),
        (value) => (value ? openNestedPreview(entryName, value) : undefined),
      )
      return
    }
    showToast(t('nested.openFailed', { error: localizeError(res.error || t('common.unknown')) }), 'error', 5200)
    return
  }
  openDialog({ type: 'nested', entry: entryName, data: res.data })
}

// ============================================================================
// 删除归档条目
// ============================================================================

export function deleteAction() {
  if (blockIfBusy()) return
  if (state.mode === 'files') {
    if (state.fileSelection.size) {
      // 文件模式下的 Delete 只移出压缩源，绝不删除磁盘文件。
      const before = state.sources.length
      for (const path of state.fileSelection) setFileSource(path, false)
      const removed = before - state.sources.length
      setStatus(removed ? t('browser.removedSources', { n: removed }) : t('delete.notInSources'), 'muted')
      rerender()
    } else {
      showToast(t('delete.needEntryOrSource'), 'info', 3000)
    }
    return
  }
  if (!state.archivePath || !state.archive) {
    showToast(t('delete.openFirst'), 'warning', 2600)
    return
  }
  if (!state.archive.supports_write) {
    showToast(t('delete.rarReadonly'), 'warning', 3400)
    return
  }
  if (state.archive.is_split) {
    showToast(t('delete.splitUnsupported'), 'warning', 3200)
    return
  }
  if (!state.entrySelection.size) {
    showToast(t('delete.needSelection'), 'warning', 2800)
    return
  }
  const ordered = (state.archive.entries || [])
    .map((e) => e.name)
    .filter((name) => state.entrySelection.has(name))
  for (const name of state.entrySelection) if (!ordered.includes(name)) ordered.push(name)
  openDialog({ type: 'delete', names: ordered })
}

export async function confirmDelete() {
  const d = state.dialog
  if (!d || d.type !== 'delete') return
  const archive = state.archivePath
  if (!archive) return
  const names = [...d.names]
  state.dialog = null
  const res = await startTask('delete', t('menu.deleteSelected'), () => api.deleteEntries(archive, names))
  if (res.ok) {
    const msg = typeof res.data === 'string' && res.data ? res.data : t('delete.done')
    await loadArchive(archive)
    setStatus(msg, 'success')
    showToast(msg, 'success', 4200)
  } else {
    reportResult(res, t('delete.done'), t('delete.failed'))
  }
}

// ============================================================================
// 校验 / 修复
// ============================================================================

/** 校验 / 修复情况统一在校验结果弹出框展示，不使用 toast 提醒。 */
function showCheckResultDialog(title, body, kind = 'info') {
  setStatus(title, kind)
  openDialog({
    type: 'message',
    title,
    body,
    confirmLabel: t('common.ok'),
  })
}

export async function testArchiveAction() {
  if (blockIfBusy()) return
  const target = currentExtractTarget()
  if (!target) {
    showToast(t('extract.needTarget'), 'warning', 3200)
    return
  }
  const password = state.archivePath && samePath(state.archivePath, target) ? (state.archivePassword || '') : ''
  await checkArchive(target, password, false)
}

export async function repairArchiveAction() {
  if (blockIfBusy()) return
  const target = currentExtractTarget()
  if (!target) {
    showToast(t('extract.needTarget'), 'warning', 3200)
    return
  }
  if (!canRepairTarget()) {
    showToast(t('check.zipOnly'), 'warning', 3200)
    return
  }
  const password = state.archivePath && samePath(state.archivePath, target) ? (state.archivePassword || '') : ''
  await checkArchive(target, password, true)
}

/**
 * 先校验归档；仅当 `withRepair` 且校验不通过时才执行修复并生成新文件。
 * 校验与修复情况都在同一个消息弹出框中展示。
 */
async function checkArchive(target, password, withRepair) {
  const sameArchive = state.archivePath && samePath(state.archivePath, target)
  const testRes = await startTask('test', t('check.running'), () => api.testArchive(target, password || null))
  if (testRes.ok) {
    if (sameArchive) state.archivePassword = password || ''
    const detail = typeof testRes.data === 'string' && testRes.data ? testRes.data : t('check.passed')
    const body = withRepair ? `${detail}\n\n${t('check.noRepairNeeded')}` : detail
    showCheckResultDialog(t('check.title'), body, 'success')
    return
  }
  if (!password && looksLikePasswordError(testRes.error)) {
    openPasswordDialog(
      t('common.inputPassword'),
      t('password.testHint', { error: localizeError(testRes.error || '') }),
      (pw) => { if (pw) checkArchive(target, pw, withRepair) },
    )
    return
  }
  const testError = testRes.error || t('common.unknown')
  if (!withRepair) {
    showCheckResultDialog(t('check.title'), t('check.failed', { error: localizeError(testError) }), 'error')
    return
  }

  // 仅校验不通过才进入修复，输出到同目录新的 .repaired.zip，原包不变。
  const repairRes = await startTask('repair', t('check.runRepair'), () => api.repairArchive(target, password || null))
  if (repairRes.ok) {
    if (sameArchive) state.archivePassword = password || ''
    const detail = typeof repairRes.data === 'string' && repairRes.data ? repairRes.data : t('check.repairDone')
    showCheckResultDialog(t('check.bothTitle'), t('check.combined', { test: localizeError(testError), repair: detail }), 'success')
    return
  }
  if (!password && looksLikePasswordError(repairRes.error)) {
    openPasswordDialog(
      t('common.inputPassword'),
      t('password.repairHint', { error: localizeError(repairRes.error || '') }),
      (pw) => { if (pw) checkArchive(target, pw, true) },
    )
    return
  }
  showCheckResultDialog(t('check.bothTitle'), t('check.combinedFailed', { test: localizeError(testError), error: localizeError(repairRes.error || t('common.unknown')) }), 'error')
}

// ============================================================================
// 密码输入
// ============================================================================

export function openPasswordDialog(title, hint, onSubmit) {
  openDialog({ type: 'password', title, hint, value: '', showPassword: false, onSubmit })
}

export function togglePasswordDialogVisibility() {
  const d = state.dialog
  if (d && d.type === 'password') {
    d.showPassword = !d.showPassword
    refreshDialog()
  }
}

export async function confirmPasswordDialog() {
  const d = state.dialog
  if (!d || d.type !== 'password') return
  const value = d.value || ''
  const onSubmit = d.onSubmit
  state.dialog = null
  refreshDialog()
  if (onSubmit) await onSubmit(value)
}
