//! 设置对话框逻辑：主题预览、文件关联、右键菜单、默认项、保存/恢复默认。

import { api } from './api.js'
import { state, applyTheme, showToast, setStatus, newSettingsDraft } from './state.js'
import { blockIfBusy, openDialog, refreshDialog, rerender } from './runtime.js'
import { t, applyAppLocale } from './i18n.js'

export async function openSettingsDialog() {
  if (blockIfBusy()) return
  const res = await api.readSettings()
  if (!res.ok || !res.data) {
    showToast(res.error || t('settings.readFailed'), 'error', 3800)
    return
  }
  state.settings = res.data
  applyTheme(res.data.theme)
  setStatus(t('settings.title'), 'info')
  openDialog({ type: 'settings', ...newSettingsDraft(res.data) })
}

export function setSettingsTheme(theme) {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  d.theme = theme
  applyTheme(theme)
  refreshDialog()
}

export function setSettingsLanguage(lang) {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  d.language = lang === 'en' ? 'en' : 'zh'
  state.language = applyAppLocale(d.language)
  refreshDialog()
}

export function setSettingsFormat(format) {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  d.defaultFormat = format
  refreshDialog()
}

export function setSettingsLevel(level) {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  d.defaultLevel = Math.max(1, Math.min(9, Number(level) || 1))
  refreshDialog()
}

export function toggleSettingsAssoc(ext, checked) {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  const set = new Set(d.fileAssociations || [])
  if (checked) set.add(ext)
  else set.delete(ext)
  d.fileAssociations = (d.assocExts || []).filter((e) => set.has(e))
}

export function assocSelectAll() {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  d.fileAssociations = [...(d.assocExts || [])]
  refreshDialog()
}

export function assocInvert() {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  const current = new Set(d.fileAssociations || [])
  d.fileAssociations = (d.assocExts || []).filter((ext) => !current.has(ext))
  refreshDialog()
}

export function updateSettingsField(field, value) {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  if (field === 'defaultFolder') d.defaultFolder = value
  if (field === 'shellMenu') d.shellMenu = !!value
  if (field === 'language') d.language = value === 'en' ? 'en' : 'zh'
}

export async function browseDefaultFolder() {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  const res = await api.openFolderDialog(t('settings.pickDefaultFolder'), d.defaultFolder || state.settings?.resolved_default_folder || undefined)
  if (!res.ok) {
    showToast(res.error || t('browser.openFolderDialogFailed'), 'error', 3600)
    return
  }
  if (res.data) {
    d.defaultFolder = res.data
    refreshDialog()
  }
}

export function resetSettingsDraft() {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  const s = state.settings || {}
  d.theme = 'system'
  d.defaultFormat = 'zip'
  d.defaultLevel = 7
  d.defaultFolder = s.resolved_default_folder || ''
  d.fileAssociations = [...(d.assocExts || [])]
  d.shellMenu = false
  d.language = 'zh'
  applyTheme('system')
  refreshDialog()
  showToast(t('settings.resetToast'), 'info', 2800)
}

export async function saveSettings() {
  const d = state.dialog
  if (!d || d.type !== 'settings') return
  const folder = String(d.defaultFolder || '').trim()
  if (folder) {
    const exists = await api.pathExists(folder)
    if (!exists.ok || !exists.data) {
      showToast(t('settings.folderMissing', { folder }), 'error', 3800)
      return
    }
  }
  const level = Math.max(0, Math.min(9, Number(d.defaultLevel) || 0))
  const input = {
    theme: d.theme,
    defaultFormat: d.defaultFormat,
    defaultLevel: level,
    defaultFolder: folder || null,
    fileAssociations: [...(d.fileAssociations || [])],
    shellMenu: !!d.shellMenu,
    language: d.language || 'zh',
  }
  setStatus(t('settings.saving'), 'info')
  const res = await api.writeSettings(input)
  if (!res.ok) {
    const msg = res.error || t('settings.saveFailed')
    setStatus(t('settings.saveFailed'), 'error')
    showToast(msg, 'error', 4600)
    return
  }
  const reload = await api.readSettings()
  if (reload.ok && reload.data) {
    state.settings = reload.data
    applyTheme(reload.data.theme)
    state.language = applyAppLocale(reload.data.language || input.language)
  } else {
    applyTheme(input.theme)
    state.language = applyAppLocale(input.language)
  }
  state.dialog = null
  rerender()
  const msg = typeof res.data === 'string' && res.data ? res.data : t('settings.saved')
  setStatus(msg, 'success')
  showToast(msg, 'success', 4600)
}
