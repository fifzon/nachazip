//! 运行时辅助：任务互斥、对话框开关、压缩源去重、默认目录。

import { state, applyTheme, treeCheckedState, setFileSource, showToast } from './state.js'
import { t } from './i18n.js'
import { renderApp, renderDialogOnly } from './render.js'

export { currentExtractTarget, canRepairTarget } from './state.js'

export function isBusy() {
  return !!state.task
}

/** 有任务运行时阻止新操作并提示。返回 true 表示已阻止。 */
export function blockIfBusy() {
  if (!state.task) return false
  showToast(t('runtime.busy'), 'warning', 2600)
  return true
}

export function rerender() {
  renderApp()
}

export function refreshDialog() {
  renderDialogOnly()
}

export function openDialog(dialog) {
  state.menuOpen = null
  state.dialog = dialog
  renderDialogOnly()
  setTimeout(() => {
    const target = document.querySelector('#dialog-root input:not([type=checkbox]):not([type=radio]), #dialog-root select')
    if (target) {
      target.focus()
      // 默认文件夹路径打开时不选中，避免误触覆盖
      if (
        target.select &&
        target.type !== 'number' &&
        !target.matches('[data-field="defaultFolder"]')
      ) {
        target.select()
      }
    }
  }, 0)
}

export function closeDialog() {
  const d = state.dialog
  if (!d) return
  if (d.type === 'settings' && state.settings) {
    applyTheme(state.settings.theme)
  }
  if (d.type === 'overwrite' && d.prev) {
    state.dialog = d.prev
    renderDialogOnly()
    return
  }
  state.dialog = null
  renderDialogOnly()
}

/** 取消键 / 关闭按钮：关闭当前对话框。 */
export function cancelDialog() {
  closeDialog()
}

export function defaultStartFolder() {
  const s = state.settings
  if (s?.default_folder) return s.default_folder
  if (s?.resolved_default_folder) return s.resolved_default_folder
  return state.cwd || ''
}

export function defaultOutputFolder() {
  return state.settings?.resolved_default_folder || state.cwd || ''
}

/** 向压缩源追加路径（去重），返回新增数量。 */
export function addSources(paths) {
  let added = 0
  for (const raw of paths || []) {
    const p = String(raw || '').trim()
    if (!p) continue
    if (treeCheckedState(p, state.fileChecked, state.fileExcluded, '\\') === 'checked') continue
    setFileSource(p, true)
    added++
  }
  return added
}

export function isSource(path) {
  return treeCheckedState(path, state.fileChecked, state.fileExcluded, '\\') === 'checked'
}

export function toggleSource(path) {
  const on = treeCheckedState(path, state.fileChecked, state.fileExcluded, '\\') !== 'checked'
  setFileSource(path, on)
  return on
}

export function looksLikePasswordError(message) {
  const text = String(message || '')
  return /密码|password|encrypted|加密/i.test(text)
}
