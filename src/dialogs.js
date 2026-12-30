//! 对话框渲染（纯 HTML 字符串，事件由 main.js 统一委托）。

import { WRITABLE_FORMATS } from './api.js'
import { state, TINT_THEMES, esc, baseName, formatBytes, estimateCompressedSize } from './state.js'
import { icon } from './icons.js'
import logoUrl from './assets/logo.png'
import { t } from './i18n.js'

// 压缩格式是否支持密码加密（与后端引擎能力保持一致：ZIP / 7Z）。
function passwordSupported(format) {
  return format === 'zip' || format === '7z'
}

function overlay(inner, extra = '') {
  return `<div class="dialog-overlay" data-backdrop="dialog">
    <div class="dialog-card ${extra}" role="dialog" aria-modal="true">${inner}</div>
  </div>`
}

function footer(confirmLabel, opts = {}) {
  const { confirmAttrs = 'data-action="dialog-confirm"', danger = false, extra = '' } = opts
  return `<div class="dialog-footer">
    ${extra}
    <button class="btn btn-secondary" data-action="dialog-cancel">${t('common.cancel')}</button>
    <button class="btn ${danger ? 'btn-danger' : 'btn-primary'}" ${confirmAttrs}>${esc(confirmLabel)}</button>
  </div>`
}

function compressDialog(d) {
  const formatBtn = (value, label) => `
    <button class="flex-1 h-7 rounded-md border text-xs transition-colors ${d.format === value
      ? 'border-accent bg-accent-soft text-accent font-medium'
      : 'border-line bg-surface hover:bg-hover'}" data-action="compress-format" data-value="${value}">${label}</button>`
  const formats = WRITABLE_FORMATS.map((f) => formatBtn(f.value, f.label.replace(/\([^)]*\)$/, '').trim())).join('')
  const levels = Array.from({ length: 9 }, (_, i) => i + 1).map((n) => `
    <button type="button" data-action="compress-level" data-level="${n}"
      class="flex-1 h-5 rounded border transition-colors ${n <= d.level
        ? 'bg-accent border-accent hover:bg-accent-hover'
        : 'bg-surface border-line hover:bg-hover'}"
      title="${t('common.level', { n })}"></button>`).join('')
  const statsRow = d.stats
    ? `<div class="flex items-center justify-between gap-3 rounded-md border border-line bg-bar px-2.5 py-2 text-xs">
        <span class="text-muted">${t('compress.fileCount')} <b class="text-fg font-medium tabular-nums">${d.stats.fileCount}</b></span>
        <span class="text-muted">${t('compress.totalSize')} <b class="text-fg font-medium tabular-nums">${formatBytes(d.stats.totalBytes)}</b></span>
        <span class="text-muted">${t('compress.estimated')} <b class="text-fg font-medium tabular-nums">${formatBytes(estimateCompressedSize(d.stats.totalBytes, d.format, d.level))}</b></span>
      </div>`
    : `<div class="rounded-md border border-line bg-bar px-2.5 py-2 text-xs text-muted">${d.statsError ? t('compress.statsError') : t('compress.statsLoading')}</div>`
  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${d.bundle ? t('compress.bundleTitle') : t('compress.title')}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body">
      <div>
        <div class="form-label">${t('compress.files')}</div>
        ${statsRow}
      </div>

      <div class="grid grid-cols-[88px_1fr] items-center gap-2">
        <label class="text-sm text-muted" for="compress-format">${t('compress.format')}</label>
        <div class="flex gap-1" id="compress-format">${formats}</div>
      </div>

      <div>
        <div class="flex items-center justify-between mb-1">
          <span class="text-sm text-muted">${t('compress.level')}</span>
          <span class="text-xs font-medium text-fg">${t('common.levelShort', { n: d.level })}</span>
        </div>
        <div class="flex items-center gap-1">${levels}</div>
        <div class="flex justify-between mt-1 text-[11px] text-muted"><span>${t('compress.fast')}</span><span>${t('compress.balanced')}</span><span>${t('compress.max')}</span></div>
      </div>

      ${d.bundle ? '' : `
      <div class="grid grid-cols-[88px_1fr] items-center gap-2">
        <label class="text-sm text-muted" for="compress-password">${t('common.password')}</label>
        <div class="flex items-center gap-1.5">
          <input id="compress-password" class="input" type="text"
            data-field="password" value="${esc(d.password)}" ${passwordSupported(d.format) ? '' : 'disabled'}
            placeholder="${t('compress.passwordPlaceholder')}" autocomplete="off" />
          ${passwordSupported(d.format) ? '' : `<span class="text-xs text-muted shrink-0">${t('compress.noCrypto')}</span>`}
        </div>
      </div>
      <div class="grid grid-cols-[88px_1fr] items-center gap-2">
        <label class="text-sm text-muted" for="compress-split">${t('compress.split')}</label>
        <div class="flex items-center gap-2">
          <input id="compress-split" class="input w-32" type="number" min="0.1" step="0.1"
            data-field="split" value="${esc(d.split)}" placeholder="${t('compress.noSplit')}" />
          <span class="text-xs text-muted">${t('compress.splitHint')}</span>
        </div>
      </div>`}

      <div>
        <label class="form-label" for="compress-output">${t('compress.output')}</label>
        <div class="flex gap-1.5">
          <input id="compress-output" class="input" type="text" data-field="output"
            value="${esc(d.output)}" placeholder="${t('compress.outputPlaceholder')}" />
          <button class="btn btn-secondary shrink-0" data-action="compress-browse-output">${t('common.browse')}</button>
        </div>
        <div class="form-hint mt-1">${d.bundle
          ? t('compress.hintBundle')
          : t('compress.hintNormal')}</div>
      </div>
    </div>
    ${footer(d.bundle ? t('btn.startBundle') : t('btn.startCompress'))}
  `)
}

function extractDialog(d) {
  const selectedNote = d.selected && d.selected.length
    ? `<div class="rounded-md border border-accent/40 bg-accent-soft px-3 py-2 text-xs text-accent">
         ${t('extract.selectedNote', { n: d.selected.length })}
       </div>`
    : `<div class="rounded-md border border-line bg-bar px-3 py-2 text-xs text-muted">${t('extract.allNote')}</div>`
  // 仅加密归档显示密码输入框；非加密归档不显示。
  const passwordSection = d.encrypted
    ? `<div>
        <label class="form-label" for="extract-password">${icon('lock', 'w-3.5 h-3.5 inline-block mr-1 text-warning-600')}${t('common.archivePassword')}</label>
        <input id="extract-password" class="input" type="password" data-field="password"
          value="${esc(d.password || '')}" placeholder="${t('extract.passwordPlaceholder')}" autocomplete="off" />
        <div class="form-hint mt-1">${t('extract.passwordNote')}</div>
      </div>`
    : ''
  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${t('extract.title')}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body">
      <div>
        <div class="form-label">${t('extract.archive')}</div>
        <div class="rounded-md border border-line bg-bar px-3 py-2 text-sm truncate" title="${esc(d.target)}">${icon('archive', 'w-4 h-4 inline-block mr-1.5 text-accent')}${esc(baseName(d.target))}</div>
        <div class="text-[11px] text-muted mt-1 break-all">${esc(d.target)}</div>
      </div>
      ${selectedNote}
      ${passwordSection}
      <div>
        <label class="form-label" for="extract-dest">${t('extract.dest')}</label>
        <div class="flex gap-1.5">
          <input id="extract-dest" class="input" type="text" data-field="dest" value="${esc(d.dest)}" placeholder="${t('extract.destPlaceholder')}" />
          <button class="btn btn-secondary shrink-0" data-action="extract-browse-dest">${t('common.browse')}</button>
        </div>
        <div class="form-hint mt-1">${t('extract.destHint')}</div>
      </div>
    </div>
    ${footer(t('btn.startExtract'))}
  `)
}

function overwriteDialog(d) {
  const option = (value, title, desc) => `
    <label class="flex items-start gap-2.5 px-3 py-2.5 rounded-md border cursor-pointer transition-colors ${d.policy === value
      ? 'border-accent bg-accent-soft' : 'border-line hover:bg-hover'}">
      <input type="radio" name="overwrite-policy" class="mt-1" data-field="overwritePolicy" value="${value}" ${d.policy === value ? 'checked' : ''} />
      <span>
        <span class="block text-sm font-medium">${title}</span>
        <span class="block text-xs text-muted mt-0.5">${desc}</span>
      </span>
    </label>`
  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${t('overwrite.title')}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body">
      <div class="flex items-start gap-2 rounded-md border border-warning-300 bg-warning-50 px-3 py-2 text-xs text-warning-800">
        ${icon('warning', 'w-4 h-4 shrink-0 mt-0.5')}
        <span>${t('overwrite.desc', { n: d.conflicts })}</span>
      </div>
      <div class="space-y-2">
        ${option('overwrite', t('overwrite.overwrite'), t('overwrite.overwriteDesc'))}
        ${option('skip', t('overwrite.skip'), t('overwrite.skipDesc'))}
        ${option('rename', t('overwrite.rename'), t('overwrite.renameDesc'))}
      </div>
    </div>
    ${footer(t('btn.continueExtract'))}
  `)
}

function deleteDialog(d) {
  const preview = d.names.slice(0, 8).map((name) =>
    `<li class="truncate" title="${esc(name)}">• ${esc(name)}</li>`).join('')
  const more = d.names.length > 8 ? `<li class="text-muted">${t('delete.more', { n: d.names.length })}</li>` : ''
  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${t('delete.title')}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body">
      <div class="flex items-start gap-2 rounded-md border border-error-200 bg-error-50 px-3 py-2 text-xs text-error-700">
        ${icon('warning', 'w-4 h-4 shrink-0 mt-0.5')}
        <span>${t('delete.desc', { n: d.names.length })}</span>
      </div>
      <ul class="max-h-36 overflow-y-auto rounded-md border border-line bg-bar px-3 py-2 text-xs space-y-0.5">${preview}${more}</ul>
    </div>
    ${footer(t('delete.confirm'), { danger: true })}
  `)
}

function settingsDialog(d, settings) {
  // 设置弹出框仅展示浅绿 / 浅红 / 浅橙；旧配置中的浅蓝 / 浅青仍可正常显示。
  const hiddenTints = new Set(['light_blue', 'light_cyan'])
  const visibleTints = TINT_THEMES.filter(([value]) => !hiddenTints.has(value))
  const tintActive = /^light_/.test(String(d.theme || ''))
  const modeActive = (value) => (value === d.theme || (value === 'light' && tintActive))
  const modeBtn = (value, label) => `
    <button class="flex-1 h-8 rounded-md border text-sm transition-colors ${modeActive(value)
      ? 'border-accent bg-accent-soft text-accent font-medium'
      : 'border-line bg-surface hover:bg-hover'}" data-action="settings-theme" data-value="${value}">${label}</button>`
  const tintBtns = visibleTints.map(([value, color]) => `
    <button class="flex-1 h-8 rounded-md border text-xs flex items-center justify-center gap-1.5 transition-colors ${d.theme === value
      ? 'border-accent bg-accent-soft text-accent font-medium'
      : 'border-line bg-surface hover:bg-hover'}" data-action="settings-theme" data-value="${value}">
      <span class="w-2.5 h-2.5 rounded-sm" style="background:${color}"></span>${t('theme.' + value)}
    </button>`).join('')

  let assocSection = `<div class="text-xs text-muted">${t('settings.assocUnsupported')}</div>`
  if (settings.assoc_supported) {
    const assocState = new Map((settings.associations || []).map((a) => [a.ext, a.associated]))
    const items = (d.assocExts || []).map((ext) => {
      const checked = d.fileAssociations.includes(ext)
      const actual = assocState.get(ext)
      return `<label class="flex items-center gap-1.5 text-xs cursor-pointer select-none" title="${t('settings.assocState', { state: actual ? t('settings.associated') : t('settings.notAssociated') })}">
        <input type="checkbox" data-field="assoc" data-ext="${esc(ext)}" ${checked ? 'checked' : ''} />
        <span>.${esc(ext)}</span>
        ${actual ? `<span class="w-1.5 h-1.5 rounded-full bg-success-500" title="${t('settings.associated')}"></span>` : ''}
      </label>`
    }).join('')
    assocSection = `
      <div class="flex items-center gap-2">
        <button class="btn btn-secondary btn-sm" data-action="assoc-all">${t('settings.assocAll')}</button>
        <button class="btn btn-secondary btn-sm" data-action="assoc-invert">${t('settings.assocInvert')}</button>
        <span class="text-[11px] text-muted ml-auto">${t('settings.assocNote')}</span>
      </div>
      <div class="grid grid-cols-4 gap-x-2 gap-y-2 rounded-md border border-line bg-bar px-3 py-2.5 mt-2">${items}</div>`
  }

  const formatBtn = (value, label) => `
    <button class="flex-1 h-7 rounded-md border text-xs transition-colors ${d.defaultFormat === value
      ? 'border-accent bg-accent-soft text-accent font-medium'
      : 'border-line bg-surface hover:bg-hover'}" data-action="settings-format" data-value="${value}">${label}</button>`
  // 与压缩弹出框保持一致：共用 WRITABLE_FORMATS 的顺序与标签。
  const formats = WRITABLE_FORMATS.map((f) => formatBtn(f.value, f.label.replace(/\([^)]*\)$/, '').trim())).join('')
  const levelSegs = Array.from({ length: 9 }, (_, i) => i + 1).map((n) => `
    <button class="flex-1 h-[18px] rounded-md border transition-colors ${n <= d.defaultLevel
      ? 'bg-accent border-accent hover:bg-accent-hover' : 'bg-surface border-line hover:bg-hover'}"
      data-action="settings-level" data-level="${n}" title="${t('common.level', { n })}"></button>`).join('')

  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${t('settings.title')}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body">
      <div>
        <div class="form-label">${t('settings.appearance')}</div>
        <div class="flex gap-1.5">${modeBtn('system', t('theme.system'))}${modeBtn('light', t('theme.light'))}${modeBtn('dark', t('theme.dark'))}</div>
        <div class="flex gap-1.5 mt-1.5">${tintBtns}</div>
      </div>

      <div>
        <div class="form-label">${t('settings.language')}</div>
        <div class="flex gap-1.5">
          <button class="flex-1 h-8 rounded-md border text-sm transition-colors ${d.language !== 'en'
            ? 'border-accent bg-accent-soft text-accent font-medium'
            : 'border-line bg-surface hover:bg-hover'}" data-action="settings-language" data-value="zh">${t('settings.langZh')}</button>
          <button class="flex-1 h-8 rounded-md border text-sm transition-colors ${d.language === 'en'
            ? 'border-accent bg-accent-soft text-accent font-medium'
            : 'border-line bg-surface hover:bg-hover'}" data-action="settings-language" data-value="en">${t('settings.langEn')}</button>
        </div>
      </div>

      <div>
        <div class="form-label">${t('settings.assoc')}</div>
        ${assocSection}
      </div>

      ${settings.shell_menu_supported ? `
      <label class="flex items-center gap-2 text-sm cursor-pointer select-none">
        <input type="checkbox" data-field="shellMenu" ${d.shellMenu ? 'checked' : ''} />
        <span>${t('settings.shellMenu')}</span>
        <span class="text-[11px] text-muted ml-auto">${settings.shell_menu_installed ? t('settings.shellInstalled') : t('settings.shellNotInstalled')}</span>
      </label>` : ''}

      <div>
        <div class="form-label">${t('settings.defaultFormat')}</div>
        <div class="flex gap-1">${formats}</div>
      </div>

      <div>
        <div class="flex items-center justify-between mb-1">
          <span class="form-label mb-0">${t('settings.defaultLevel')}</span>
          <span class="text-xs text-fg">${t('common.levelShort', { n: d.defaultLevel })}</span>
        </div>
        <div class="flex items-center gap-1">${levelSegs}</div>
      </div>

      <div>
        <label class="form-label" for="settings-folder">${t('settings.defaultFolder')}</label>
        <div class="flex gap-1.5">
          <input id="settings-folder" class="input" type="text" data-field="defaultFolder" value="${esc(d.defaultFolder)}" placeholder="${t('settings.defaultFolderPlaceholder')}" />
          <button class="btn btn-secondary shrink-0" data-action="settings-browse-folder">${t('common.browse')}</button>
        </div>
      </div>

    </div>
    <div class="dialog-footer">
      <button class="btn btn-secondary mr-auto" data-action="settings-reset">${t('common.reset')}</button>
      <button class="btn btn-secondary" data-action="dialog-cancel">${t('common.cancel')}</button>
      <button class="btn btn-primary" data-action="dialog-confirm">${t('common.save')}</button>
    </div>
  `, 'max-w-lg')
}

function passwordDialog(d) {
  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${esc(d.title || t('common.inputPassword'))}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body">
      ${d.hint ? `<div class="text-xs text-muted">${esc(d.hint)}</div>` : ''}
      <div>
        <label class="form-label" for="password-dialog-input">${t('common.archivePassword')}</label>
        <div class="flex gap-1.5">
          <input id="password-dialog-input" class="input" type="${d.showPassword ? 'text' : 'password'}"
            data-field="password" value="${esc(d.value || '')}" placeholder="${t('common.enterPassword')}" autocomplete="off" />
          <button class="btn btn-secondary btn-sm shrink-0" data-action="password-toggle">${d.showPassword ? t('common.hide') : t('common.show')}</button>
        </div>
      </div>
    </div>
    ${footer(t('common.ok'))}
  `)
}

/** 嵌套归档预览：展示归档内压缩包的文件树（只读）。 */
function nestedDialog(d) {
  const data = d.data || {}
  const entries = Array.isArray(data.entries) ? data.entries : []
  const rows = entries.map((e) => {
    const raw = String(e.name || '').replace(/\/+$/, '')
    const depth = (raw.match(/\//g) || []).length
    const display = raw.slice(raw.lastIndexOf('/') + 1) || raw
    const size = e.is_dir ? '' : formatBytes(e.size)
    return `<div class="flex items-center gap-2 py-1 text-sm rounded hover:bg-bar" style="padding-left:${depth * 16}px">
      ${icon(e.is_dir ? 'folder' : 'file', `w-4 h-4 shrink-0 ${e.is_dir ? 'text-accent' : 'text-muted'}`)}
      <span class="truncate ${e.is_dir ? 'text-fg' : 'text-fg/90'}" title="${esc(e.name)}">${esc(display)}</span>
      ${e.encrypted ? `<span class="shrink-0 text-warning-600" title="${esc(t('common.encrypted'))}">${icon('lock', 'w-3 h-3')}</span>` : ''}
      ${size ? `<span class="ml-auto shrink-0 text-xs text-muted tabular-nums">${size}</span>` : ''}
    </div>`
  }).join('')
  const meta = [
    data.format_display || data.format || '',
    data.is_encrypted ? t('common.encrypted') : '',
    t('common.items', { n: entries.length }),
  ].filter(Boolean).join(' · ')
  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${t('nested.title', { name: esc(baseName(d.entry || '')) })}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body">
      <div class="text-xs text-muted">${esc(meta)}</div>
      <div class="max-h-[360px] overflow-y-auto rounded-md border border-line p-2">
        ${rows || `<div class="py-6 text-center text-sm text-muted">${t('common.empty')}</div>`}
      </div>
      <div class="form-hint">${t('nested.hint')}</div>
    </div>
    <div class="dialog-footer">
      <button class="btn btn-primary" data-action="dialog-cancel">${t('common.close')}</button>
    </div>
  `, 'max-w-lg')
}

function messageDialog(d) {
  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${esc(d.title || t('common.hint'))}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body">
      <div class="whitespace-pre-wrap break-words leading-relaxed">${esc(d.body || '')}</div>
    </div>
    <div class="dialog-footer">
      <button class="btn btn-primary" data-action="dialog-confirm">${esc(d.confirmLabel || t('common.ok'))}</button>
    </div>
  `)
}

function confirmDialog(d) {
  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${esc(d.title || t('common.confirm'))}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body">
      <div class="whitespace-pre-wrap break-words leading-relaxed">${esc(d.message || '')}</div>
    </div>
    ${footer(d.confirmLabel || t('common.ok'), { danger: !!d.danger })}
  `)
}

function bundleYamlDialog(d) {
  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${t('yaml.importTitle')}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body">
      <div class="text-sm">${t('yaml.importDesc')}</div>
      <div class="rounded-md border border-line bg-bar px-3 py-2 text-xs break-all">${esc(d.path)}</div>
      <div class="form-hint">${t('yaml.importHint')}</div>
    </div>
    ${footer(t('btn.startBundle'))}
  `)
}

function aboutDialog() {
  const version = state.settings?.app_version || '0.1.0'
  const a = state.about || { status: 'idle' }
  let updateBox = ''
  if (a.status === 'checking' || a.status === 'idle') {
    updateBox = `<div class="flex items-center gap-2 text-xs text-muted">
      <span class="inline-block w-3 h-3 rounded-full border-2 border-accent border-t-transparent animate-spin"></span>
      ${t('about.checking')}
    </div>`
  } else if (a.status === 'uptodate') {
    updateBox = `<div class="rounded-md border border-success-600/40 bg-success-100 px-3 py-2 text-xs text-success-700">
      ${t('about.uptodate', { version: esc(version) })}
    </div>`
  } else if (a.status === 'available' && a.info) {
    updateBox = `
      <div class="rounded-md border border-accent/40 bg-accent-soft px-3 py-2.5 space-y-2">
        <div class="flex items-center justify-between gap-2">
          <span class="text-sm font-medium text-accent">${t('about.newVersion', { version: esc(a.info.latest_version) })}</span>
          <span class="text-[11px] text-muted">${esc((a.info.published_at || '').slice(0, 10))}</span>
        </div>
        ${a.info.release_notes ? `<div class="text-xs whitespace-pre-wrap break-words leading-relaxed max-h-28 overflow-y-auto text-fg/90">${esc(a.info.release_notes)}</div>` : ''}
        <div class="flex items-center gap-2">
          ${a.info.asset_url
            ? `<button class="btn btn-primary btn-sm" data-action="about-download-update">${a.downloadError ? t('about.redownload') : t('about.downloadAndUpdate')}</button>`
            : ''}
          <button class="btn btn-secondary btn-sm" data-action="about-open-release">${t('about.openRelease')}</button>
        </div>
        ${a.downloadError ? `<div class="text-xs text-error-700">${esc(a.downloadError)}</div>` : ''}
      </div>`
  } else if (a.status === 'downloading') {
    const p = a.progress || { percent: 0 }
    updateBox = `
      <div class="rounded-md border border-accent/40 bg-accent-soft px-3 py-2.5 space-y-2">
        <div class="flex items-center justify-between text-xs">
          <span class="font-medium text-accent">${t('about.downloading', { version: esc(a.info?.latest_version || '') })}</span>
          <span id="about-progress-text">${p.percent || 0}%</span>
        </div>
        <div class="w-full h-1.5 rounded-full bg-line overflow-hidden">
          <div id="about-progress-bar" class="h-full bg-accent transition-all duration-200" style="width:${p.percent || 0}%"></div>
        </div>
        <div class="flex justify-end">
          <button class="btn btn-secondary btn-sm" data-action="about-cancel-update">${t('about.cancelDownload')}</button>
        </div>
      </div>`
  } else if (a.status === 'downloaded' && a.downloaded) {
    updateBox = `
      <div class="rounded-md border border-success-600/40 bg-success-100 px-3 py-2.5 space-y-2">
        <div class="text-xs text-success-700 font-medium">${t('about.downloaded', { name: esc(a.downloaded.file_name) })}</div>
        <div class="text-xs text-muted break-all">${esc(a.downloaded.file_path)}</div>
        <div class="flex items-center gap-2">
          <button class="btn btn-primary btn-sm" data-action="about-install-update">${t('about.installNow')}</button>
          <button class="btn btn-secondary btn-sm" data-action="about-open-updates-dir">${t('about.openDownloadsDir')}</button>
        </div>
      </div>`
  } else if (a.status === 'error') {
    updateBox = `
      <div class="rounded-md border border-warning-300 bg-warning-50 px-3 py-2.5 space-y-2">
        <div class="text-xs text-warning-800">${esc(a.error || t('about.checkFailed'))}</div>
        <button class="btn btn-secondary btn-sm" data-action="about-open-release">${t('about.openRelease')}</button>
      </div>`
  }
  return overlay(`
    <div class="dialog-header">
      <span class="dialog-title">${t('about.title', { name: t('app.name') })}</span>
      <button class="btn-icon" data-action="dialog-cancel" title="${t('common.close')}">${icon('close')}</button>
    </div>
    <div class="dialog-body space-y-3">
      <div class="flex items-center gap-3">
        <img src="${esc(logoUrl)}" alt="" class="w-12 h-12 rounded-lg object-cover shrink-0" draggable="false" />
        <div>
          <div class="text-base font-semibold">${t('app.name')} ${esc(version)}</div>
          <div class="text-xs text-muted">${t('app.tagline')}</div>
        </div>
      </div>
      <div class="text-xs leading-relaxed text-fg/80">
        ${t('about.tech')}<br />
        ${t('about.formats')}<br />
        ${t('about.features')}
      </div>
      <div class="border-t border-line pt-3">
        <div class="flex items-center justify-between mb-2">
          <span class="text-sm font-semibold">${t('about.updates')}</span>
          <span class="text-[11px] text-muted">GitHub Releases · ${esc(a.info?.repo || 'github')}</span>
        </div>
        ${updateBox}
      </div>
    </div>
    <div class="dialog-footer">
      <button class="btn btn-secondary" data-action="about-check-update">${t('about.recheck')}</button>
      <button class="btn btn-primary" data-action="dialog-cancel">${t('common.close')}</button>
    </div>
  `, 'max-w-[480px]')
}

export function renderDialogHtml() {
  const d = state.dialog
  if (!d) return ''
  switch (d.type) {
    case 'compress': return compressDialog(d)
    case 'extract': return extractDialog(d)
    case 'overwrite': return overwriteDialog(d)
    case 'delete': return deleteDialog(d)
    case 'settings': return settingsDialog(d, state.settings || {})
    case 'password': return passwordDialog(d)
    case 'nested': return nestedDialog(d)
    case 'message': return messageDialog(d)
    case 'confirm': return confirmDialog(d)
    case 'bundle-yaml': return bundleYamlDialog(d)
    case 'about': return aboutDialog()
    default: return ''
  }
}
