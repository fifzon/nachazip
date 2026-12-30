//! 全局事件委托：点击 / 双击 / 变更 / 输入 / 键盘快捷键。

import { api } from './api.js'
import { state, showToast, setStatus, renderToastDom, syncFileSources } from './state.js'
import { t } from './i18n.js'
import { renderDialogOnly } from './render.js'
import { blockIfBusy, cancelDialog, closeDialog, refreshDialog, rerender } from './runtime.js'
import {
  navigate, handleTreeNavigate, toggleTree, toggleSidebar, toggleFileTreeExpand,
  toggleFileSourceChecked, toggleEntryChecked, openArchiveDialog, openRecent, removeRecent,
  toggleAllVisibleSources, removeSource, clearSources, revealSource, selectFileRow, dblclickFileRow, selectEntryRow,
  toggleAllEntries, toggleEntryExpand, selectAll, sortFiles, sortEntries, backToFiles, goUp,
  refreshCurrent, openDefaultFolder, startPathEdit, cancelPathEdit, navigatePathCrumb,
} from './browser.js'
import {
  openCompressDialog, updateCompressField, setCompressLevel, browseCompressOutput,
  confirmCompress, extractAction, updateExtractField, browseExtractDest,
  confirmExtract, setOverwritePolicy, confirmOverwrite, deleteAction, confirmDelete, testArchiveAction,
  repairArchiveAction, openBundleYamlDialog, confirmBundleYaml, exportBundleYaml, cancelTask, togglePasswordDialogVisibility,
  confirmPasswordDialog, dblclickEntryRow,
} from './tasks.js'
import {
  openSettingsDialog, setSettingsTheme, setSettingsLanguage, setSettingsFormat, setSettingsLevel, toggleSettingsAssoc,
  assocSelectAll, assocInvert, updateSettingsField, browseDefaultFolder, resetSettingsDraft, saveSettings,
} from './settings.js'
import {
  checkForUpdate, downloadUpdate, cancelUpdateDownload, installDownloadedUpdate,
  openUpdateReleasePage, openUpdatesFolder,
} from './updater.js'

// ============================================================================
// 辅助
// ============================================================================

function dialogConfirm() {
  const d = state.dialog
  if (!d) return
  switch (d.type) {
    case 'compress': return confirmCompress()
    case 'extract': return confirmExtract()
    case 'overwrite': return confirmOverwrite()
    case 'delete': return confirmDelete()
    case 'bundle-yaml': return confirmBundleYaml()
    case 'password': return confirmPasswordDialog()
    case 'settings': return saveSettings()
    case 'message': {
      const action = d.action
      state.dialog = null
      refreshDialog()
      if (action) return action()
      return
    }
    case 'confirm': {
      const action = d.action
      state.dialog = null
      refreshDialog()
      if (action) return action()
      return
    }
    default:
      closeDialog()
  }
}

function newCompressSession() {
  if (blockIfBusy()) return
  state.fileChecked = new Set()
  state.fileExcluded = new Set()
  syncFileSources()
  state.fileSelection = new Set()
  state.lastFileIndex = null
  state.mode = 'files'
  state.archive = null
  state.archivePath = null
  state.entrySelection = new Set()
  state.entryChecked = new Set()
  state.entryExcluded = new Set()
  state.dialog = null
  state.menuOpen = null
  setStatus(t('browser.newCompress'), 'info')
  rerender()
}

function showShortcuts() {
  state.dialog = {
    type: 'message',
    title: t('shortcuts.title'),
    body: t('shortcuts.lines').join('\n'),
    confirmLabel: t('common.gotIt'),
  }
  setStatus(t('shortcuts.title'), 'info')
  renderDialogOnly()
}

function showAbout() {
  state.about = { status: 'checking', info: null, error: '', downloadError: '', progress: null, downloaded: null }
  state.dialog = { type: 'about' }
  setStatus(t('about.title', { name: t('app.name') }), 'info')
  renderDialogOnly()
  checkForUpdate()
}

// ============================================================================
// 点击
// ============================================================================

async function handleWindowControl(action) {
  if (action === 'win-min') {
    const res = await api.windowMinimize()
    if (!res.ok) showToast(res.error || t('win.minFailed'), 'error', 3000)
    return res
  }
  if (action === 'win-max') {
    // 切换期间 Windows 会连续触发 resize，短暂忽略以避免覆盖命令返回的权威状态。
    state.ignoreResizeSyncUntil = Date.now() + 600
    const res = await api.windowToggleMaximize()
    if (res.ok) {
      state.isMaximized = !!res.data
      rerender()
    } else {
      showToast(res.error || t('win.maxFailed'), 'error', 3000)
    }
    return res
  }
  if (action === 'win-close') {
    const res = await api.windowClose()
    if (!res.ok) showToast(res.error || t('win.closeFailed'), 'error', 3000)
    return res
  }
}

export function handleClick(e) {
  const target = e.target
  if (!(target instanceof Element)) return

  // 点击模态遮罩：关闭（设置取消时恢复原主题，覆盖策略返回解压设置）。
  if (target.dataset && target.dataset.backdrop === 'dialog') {
    cancelDialog()
    return
  }

  // 路径编辑态：点击输入框或“取消”按钮以外的区域，自动退出编辑、
  // 回到文件夹可点击的路径显示模型，不再处理本次点击。
  if (state.pathEditing) {
    const editUI = target.closest('#path-input, [data-action="cancel-path-edit"]')
    if (!editUI) {
      cancelPathEdit()
      return
    }
  }

  const actionEl = target.closest('[data-action]')
  const action = actionEl?.dataset.action

  // 菜单开合：点击其他位置先收起菜单。
  if (action === 'toggle-menu') {
    const menu = actionEl.dataset.menu
    state.menuOpen = state.menuOpen === menu ? null : menu
    rerender()
    return
  }
  if (state.menuOpen) {
    state.menuOpen = null
    rerender()
    if (!action) return
  }

  if (action) {
    switch (action) {
      // 菜单 / 全局
      case 'open-archive': return openArchiveDialog()
      case 'new-compress': return newCompressSession()
      case 'import-bundle': return openBundleYamlDialog()
      case 'export-bundle': return exportBundleYaml()
      case 'open-default-folder': return openDefaultFolder()
      case 'quit': api.quitApp(); return
      case 'open-compress': return openCompressDialog()
      case 'open-bundle': return openCompressDialog({ bundle: true })
      case 'open-extract': return extractAction()
      case 'test': return testArchiveAction()
      case 'repair': return repairArchiveAction()
      case 'delete': return deleteAction()
      case 'select-all': return selectAll()
      case 'clear-sources': return clearSources()
      case 'refresh': return refreshCurrent()
      case 'show-shortcuts': return showShortcuts()
      case 'show-about': return showAbout()
      case 'open-settings': return openSettingsDialog()
      case 'win-min': return handleWindowControl('win-min')
      case 'win-max': return handleWindowControl('win-max')
      case 'win-close': return handleWindowControl('win-close')

      // 侧边栏 / 路径栏 / 表格
      case 'tree-toggle': return toggleTree(actionEl.dataset.path)
      case 'file-tree-toggle': return toggleFileTreeExpand(actionEl.dataset.path)
      case 'navigate': return handleTreeNavigate(actionEl.dataset.path)
      case 'toggle-sidebar': return toggleSidebar(actionEl.dataset.section)
      case 'reveal-source': return revealSource(actionEl.dataset.path)
      case 'remove-source': return removeSource(actionEl.dataset.path)
      case 'open-recent': return openRecent(actionEl.dataset.path)
      case 'remove-recent': return removeRecent(actionEl.dataset.path)
      case 'back-to-files': return backToFiles()
      case 'go-up': return goUp()
      case 'path-crumb': return navigatePathCrumb(actionEl.dataset.path)
      case 'edit-path': if (state.pathEditing) return; return startPathEdit()
      case 'cancel-path-edit': return cancelPathEdit()
      case 'sort-files': return sortFiles(actionEl.dataset.key)
      case 'sort-entries': return sortEntries(actionEl.dataset.key)
      case 'toggle-entry-expand': return toggleEntryExpand(actionEl.dataset.path)

      // 进度 / Toast
      case 'cancel-task': return cancelTask()
      case 'toast-close':
        state.toast = null
        renderToastDom()
        return

      // 对话框通用
      case 'dialog-cancel': return cancelDialog()
      case 'dialog-confirm': return dialogConfirm()

      // 压缩 / 打包对话框
      case 'compress-level': return setCompressLevel(actionEl.dataset.level)
      case 'compress-format': return updateCompressField('format', actionEl.dataset.value)
      case 'compress-browse-output': return browseCompressOutput()

      // 解压对话框
      case 'extract-browse-dest': return browseExtractDest()

      // 设置对话框
      case 'settings-theme': return setSettingsTheme(actionEl.dataset.value)
      case 'settings-language': return setSettingsLanguage(actionEl.dataset.value)
      case 'assoc-all': return assocSelectAll()
      case 'assoc-invert': return assocInvert()
      case 'settings-format': return setSettingsFormat(actionEl.dataset.value)
      case 'settings-level': return setSettingsLevel(actionEl.dataset.level)
      case 'settings-browse-folder': return browseDefaultFolder()
      case 'settings-reset': return resetSettingsDraft()
      case 'password-toggle': return togglePasswordDialogVisibility()

      // 关于 / 软件更新
      case 'about-check-update': return checkForUpdate()
      case 'about-download-update': return downloadUpdate()
      case 'about-cancel-update': return cancelUpdateDownload()
      case 'about-install-update': return installDownloadedUpdate()
      case 'about-open-release': return openUpdateReleasePage()
      case 'about-open-updates-dir': return openUpdatesFolder()
      default:
        break
    }
  }

  // 表格行点击选择（复选框/按钮/输入框不触发行选择）。
  const row = target.closest('tr[data-row-type]')
  if (row && !target.closest('input, button, select, a, label')) {
    const index = Number(row.dataset.index)
    if (row.dataset.rowType === 'file') selectFileRow(index, e)
    else if (row.dataset.rowType === 'entry') selectEntryRow(index, e)
  }
}

// ============================================================================
// 双击
// ============================================================================

export function handleDblClick(e) {
  const target = e.target
  if (!(target instanceof Element)) return
  if (target.closest('input, button, select, a, label')) return
  const row = target.closest('tr[data-row-type]')
  if (row && row.dataset.rowType === 'file') {
    dblclickFileRow(Number(row.dataset.index))
  } else if (row && row.dataset.rowType === 'entry') {
    dblclickEntryRow(row.dataset.name)
  }
}

// ============================================================================
// 变更 / 输入
// ============================================================================

export function handleChange(e) {
  const target = e.target
  if (!(target instanceof HTMLInputElement || target instanceof HTMLSelectElement)) return
  const field = target.dataset.field
  if (!field) return
  const checked = target instanceof HTMLInputElement ? target.checked : false
  const value = target.value

  // 列表复选框
  if (field === 'source-check') return toggleFileSourceChecked(target.dataset.path, checked)
  if (field === 'all-sources') return toggleAllVisibleSources(checked)
  if (field === 'entry-check') return toggleEntryChecked(target.dataset.name, checked)
  if (field === 'all-entries') return toggleAllEntries(checked)

  const d = state.dialog
  if (!d) return

  if (d.type === 'compress') {
    if (field === 'format') return updateCompressField('format', value)
    return
  }
  if (d.type === 'overwrite') {
    if (field === 'overwritePolicy') {
      setOverwritePolicy(value)
      refreshDialog()
    }
    return
  }
  if (d.type === 'settings') {
    if (field === 'assoc') return toggleSettingsAssoc(target.dataset.ext, checked)
    if (field === 'shellMenu') return updateSettingsField('shellMenu', checked)
  }
}

export function handleInput(e) {
  const target = e.target
  if (!(target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement)) return
  const field = target.dataset.field
  if (!field) return
  if (field === 'pathInput') { state.pathDraft = target.value; return }
  const d = state.dialog
  if (!d) return
  if (d.type === 'compress' && ['output', 'password', 'split'].includes(field)) {
    updateCompressField(field, target.value)
  } else if (d.type === 'extract' && (field === 'dest' || field === 'password')) {
    updateExtractField(field, target.value)
  } else if (d.type === 'password' && field === 'password') {
    d.value = target.value
  } else if (d.type === 'settings' && field === 'defaultFolder') {
    updateSettingsField('defaultFolder', target.value)
  }
}

// ============================================================================
// 键盘
// ============================================================================

export function handleKeyDown(e) {
  const target = e.target
  // 复选框 / 单选框 / 按钮不应拦截全局快捷键，仅文本输入控件才算“编辑中”。
  const isTextInput = target instanceof HTMLInputElement &&
    !['checkbox', 'radio', 'button', 'submit', 'reset', 'file', 'range', 'color'].includes(target.type)
  const isEditable = target instanceof HTMLElement &&
    (isTextInput || target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement || target.isContentEditable)

  if (e.key === 'Escape') {
    if (state.menuOpen) {
      state.menuOpen = null
      rerender()
      e.preventDefault()
      return
    }
    if (state.dialog) {
      cancelDialog()
      e.preventDefault()
      return
    }
    if (state.pathEditing) {
      cancelPathEdit()
      e.preventDefault()
      return
    }
    return
  }

  // 输入框内回车：路径栏跳转 / 对话框确认
  if (e.key === 'Enter' && isEditable) {
    const targetEl = target
    if (targetEl.dataset.enter === 'navigate-path') {
      e.preventDefault()
      const value = targetEl.value.trim()
      state.pathEditing = false
      navigate(value)
      return
    }
    if (state.dialog && targetEl.tagName === 'INPUT' && targetEl.type !== 'checkbox' && targetEl.type !== 'radio') {
      const d = state.dialog
      if (d.type === 'settings') {
        targetEl.blur()
      } else {
        e.preventDefault()
        dialogConfirm()
      }
      return
    }
    return
  }

  // 模态对话框或任务运行时屏蔽全局快捷键。
  if (state.dialog || state.task) return
  if (isEditable) return

  const ctrl = e.ctrlKey || e.metaKey
  const key = e.key.toLowerCase()
  if (ctrl && key === 'o') { e.preventDefault(); openArchiveDialog(); return }
  if (ctrl && key === 'n') { e.preventDefault(); openCompressDialog(); return }
  if (ctrl && key === 'e') { e.preventDefault(); extractAction(); return }
  if (ctrl && key === 't') { e.preventDefault(); testArchiveAction(); return }
  if (ctrl && key === 'r') { e.preventDefault(); repairArchiveAction(); return }
  if (ctrl && key === 'a') { e.preventDefault(); selectAll(); return }
  if (ctrl && key === 'l') { e.preventDefault(); clearSources(); return }
  if (e.key === 'Delete') { e.preventDefault(); deleteAction(); return }
  if (e.key === 'F5') { e.preventDefault(); refreshCurrent(); return }
  if (e.key === 'F1') { e.preventDefault(); showShortcuts(); return }
  if (ctrl && e.key === ',') { e.preventDefault(); openSettingsDialog(); return }
}

export { dialogConfirm, showShortcuts, showAbout }
