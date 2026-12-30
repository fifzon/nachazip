//! 哪吒压缩 / NachaZip Tauri 前端入口：初始化、事件绑定、任务事件监听与启动动作处理。

import { listen } from '@tauri-apps/api/event'
import { api } from './api.js'
import { state, applyTheme, showToast, setStatus, TASK_KIND_LABELS, updateTaskDom } from './state.js'
import { renderApp } from './render.js'
import { handleClick, handleDblClick, handleChange, handleInput, handleKeyDown } from './events.js'
import { initBrowser, loadArchive } from './browser.js'
import { openCompressDialog, openExtractDialog } from './tasks.js'
import { addSources } from './runtime.js'
import { applyUpdateProgress } from './updater.js'
import { t, applyAppLocale } from './i18n.js'

async function handleLaunchAction() {
  const res = await api.takeLaunchAction()
  if (!res.ok || !res.data) return
  const action = res.data
  if (action.type === 'open' && action.archive) {
    // 软件启动/关联打开时不弹“打开归档失败”提醒，仅静默失败。
    await loadArchive(action.archive, { silent: true })
    return
  }
  if (action.type === 'extract' && action.archive) {
    // 打开解压设置框；加密归档由对话框内探测后显示密码输入框。
    openExtractDialog({ target: action.archive })
    return
  }
  if (action.type === 'compress' && Array.isArray(action.sources)) {
    addSources(action.sources)
    state.mode = 'files'
    setStatus(t('browser.launchSources', { n: action.sources.length }), 'info')
    renderApp()
    openCompressDialog()
  }
}

async function bindTaskEvents() {
  await listen('task-progress', (event) => {
    const p = event.payload || {}
    if (!state.task) {
      state.task = {
        taskId: p.task_id || null,
        kind: p.kind || 'compress',
        title: TASK_KIND_LABELS[p.kind] || t('common.processing'),
        file: '',
        processed: 0,
        total: 0,
        cancelling: false,
      }
      const overlay = document.querySelector('#progress-root [data-progress-bar]')
      if (!overlay) renderApp()
    }
    if (p.task_id) state.task.taskId = p.task_id
    if (p.kind) state.task.kind = p.kind
    if (!state.task.title) state.task.title = TASK_KIND_LABELS[p.kind] || t('common.processing')
    state.task.file = p.file || ''
    state.task.processed = Number(p.processed) || 0
    state.task.total = Number(p.total) || 0
    updateTaskDom()
  })

  await listen('task-finished', () => {
    state.task = null
    updateTaskDom()
  })

  await listen('update-progress', (event) => {
    applyUpdateProgress(event.payload || {})
  })
}

async function bootstrap() {
  const appRoot = document.getElementById('app')
  appRoot.addEventListener('click', handleClick)
  appRoot.addEventListener('dblclick', handleDblClick)
  appRoot.addEventListener('change', handleChange)
  appRoot.addEventListener('input', handleInput)
  window.addEventListener('keydown', handleKeyDown)
  // 桌面应用观感：非输入区域禁用 WebView 默认右键菜单（输入框保留粘贴/复制）。
  window.addEventListener('contextmenu', (e) => {
    const t = e.target
    if (!(t instanceof HTMLElement) || !t.matches('input, textarea')) e.preventDefault()
  })

  await bindTaskEvents()

  // 同步自定义标题栏的最大化 / 还原图标（含拖拽区双击与系统最大化）。
  const maximized = await api.windowIsMaximized()
  if (maximized.ok) state.isMaximized = !!maximized.data
  let resizeTimer = null
  window.addEventListener('resize', () => {
    if (resizeTimer) clearTimeout(resizeTimer)
    resizeTimer = setTimeout(async () => {
      if (Date.now() < state.ignoreResizeSyncUntil) return
      const res = await api.windowIsMaximized()
      if (res.ok && !!res.data !== state.isMaximized) {
        state.isMaximized = !!res.data
        renderApp()
      }
    }, 250)
  })

  // 首屏先渲染骨架，再读取设置与根目录。
  renderApp()

  const settings = await api.readSettings()
  if (settings.ok && settings.data) {
    state.settings = settings.data
    applyTheme(settings.data.theme)
    state.language = applyAppLocale(settings.data.language || 'zh')
  } else {
    applyTheme('system')
    state.language = applyAppLocale('zh')
    showToast(settings.error || t('browser.settingsFailed'), 'warning', 3600)
  }
  renderApp()

  await initBrowser()
  await handleLaunchAction()
}

bootstrap().catch((error) => {
  console.error(error)
  showToast(t('browser.initFailed', { error: (error && error.message) || error }), 'error', 6000)
})
