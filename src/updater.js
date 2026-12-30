//! 「关于」对话框中的软件更新流程（GitHub Releases）。

import { api } from './api.js'
import { state, showToast, setStatus, updateAboutProgressDom } from './state.js'
import { refreshDialog } from './runtime.js'
import { t } from './i18n.js'

function activeAbout() {
  return state.dialog?.type === 'about' ? state.about : null
}

export async function checkForUpdate() {
  const about = activeAbout()
  if (!about) return
  about.status = 'checking'
  about.error = ''
  about.downloadError = ''
  refreshDialog()

  const res = await api.checkUpdate()
  const cur = activeAbout()
  if (!cur) return
  if (!res.ok || !res.data) {
    cur.status = 'error'
    cur.error = res.error || t('about.checkUpdateFailed')
    refreshDialog()
    return
  }
  cur.info = res.data
  cur.status = res.data.update_available ? 'available' : 'uptodate'
  refreshDialog()
  if (cur.status === 'available') setStatus(t('about.foundNewVersion', { version: res.data.latest_version }), 'info')
}

export async function downloadUpdate() {
  const about = activeAbout()
  if (!about?.info?.asset_url || about.status === 'downloading') return
  about.status = 'downloading'
  about.downloadError = ''
  about.progress = { downloaded: 0, total: about.info.asset_size || 0, percent: 0 }
  refreshDialog()

  const res = await api.downloadUpdate(
    about.info.asset_url,
    about.info.asset_size || null,
    about.info.latest_version,
  )
  const cur = activeAbout()
  if (!cur) return
  if (!res.ok || !res.data) {
    cur.status = 'available'
    cur.downloadError = res.error || t('about.downloadFailed')
    refreshDialog()
    showToast(cur.downloadError, 'error', 4000)
    return
  }
  cur.status = 'downloaded'
  cur.downloaded = res.data
  cur.progress = null
  refreshDialog()
}

export async function cancelUpdateDownload() {
  await api.cancelUpdate()
}

export async function installDownloadedUpdate() {
  const about = activeAbout()
  const path = about?.downloaded?.file_path
  if (!path) return
  const res = await api.installUpdate(path)
  if (!res.ok) {
    showToast(res.error || t('about.installFailed'), 'error', 4000)
    return
  }
  showToast(res.data || t('about.installerStarted'), 'success', 3500)
  if (about.downloaded.is_installer) {
    setTimeout(() => api.quitApp(), 600)
  }
}

export async function openUpdateReleasePage() {
  const about = activeAbout()
  const url = about?.info?.release_url || `https://github.com/${about?.info?.repo || 'fifzon/nachazip'}/releases`
  const res = await api.openReleasePage(url)
  if (!res.ok) showToast(res.error || t('about.openReleaseFailed'), 'error', 3500)
}

export async function openUpdatesFolder() {
  const about = activeAbout()
  const path = about?.downloaded?.file_path
  if (!path) return
  const dir = path.replace(/[\\/][^\\/]*$/, '')
  const res = await api.openInExplorer(dir)
  if (!res.ok) showToast(res.error || t('about.openUpdatesDirFailed'), 'error', 3500)
}

/** 由 `update-progress` 事件调用，仅刷新进度条 DOM。 */
export function applyUpdateProgress(payload) {
  const about = activeAbout()
  if (!about || about.status !== 'downloading') return
  about.progress = {
    downloaded: Number(payload?.downloaded) || 0,
    total: Number(payload?.total) || 0,
    percent: Number(payload?.percent) || 0,
  }
  updateAboutProgressDom()
}
