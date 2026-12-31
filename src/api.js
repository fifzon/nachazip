//! Tauri 命令调用封装。
//!
//! 所有后端命令统一返回 `{ ok, data, error }`；这里再兜底捕获 invoke 异常，
//! 保证前端各处都能用同一套结构判断结果。

import { invoke } from '@tauri-apps/api/core'

export async function call(cmd, args = {}) {
  try {
    const res = await invoke(cmd, args)
    if (res && typeof res === 'object' && 'ok' in res && 'data' in res && 'error' in res) {
      return res
    }
    return { ok: true, data: res, error: null }
  } catch (e) {
    const message = typeof e === 'string' ? e : (e && e.message) || String(e)
    return { ok: false, data: null, error: message }
  }
}

export const api = {
  listArchive: (archive, password = null) => call('list_archive', { archive, password }),
  listNestedArchive: (archive, entry, password = null, nestedPassword = null) =>
    call('list_nested_archive', { archive, entry, password, nestedPassword }),
  extractArchive: (args) => call('extract_archive', args),
  compressArchive: (args) => call('compress_archive', args),
  deleteEntries: (archive, toDelete) => call('delete_entries', { archive, toDelete }),
  testArchive: (archive, password = null) => call('test_archive', { archive, password }),
  repairArchive: (archive, password = null) => call('repair_archive', { archive, password }),
  bundleArchive: (args) => call('bundle_archive', args),
  bundleFromYaml: (configPath) => call('bundle_from_yaml', { configPath }),
  detectFormat: (path) => call('detect_format', { path }),
  isSplitVolume: (path) => call('is_split_volume', { path }),
  archiveIsEncrypted: (archive) => call('archive_is_encrypted', { archive }),
  checkExtractConflicts: (archive, dest, selected = null) =>
    call('check_extract_conflicts', { archive, dest, selected }),
  pathExists: (path) => call('path_exists', { path }),
  sourceStats: (paths) => call('source_stats', { paths }),
  cancelTask: () => call('cancel_task'),
  readDir: (path) => call('read_dir', { path }),
  listRoots: () => call('list_roots'),
  openFileDialog: (title, filters = null, multiple = false, startDir = null) =>
    call('open_file_dialog', { title, filters, multiple, startDir }),
  openFolderDialog: (title, defaultPath = null) =>
    call('open_folder_dialog', { title, defaultPath }),
  saveFileDialog: (title, defaultName = null, filters = null, defaultDir = null) =>
    call('save_file_dialog', { title, defaultName, filters, defaultDir }),
  writeTextFile: (path, content) => call('write_text_file', { path, content }),
  openInExplorer: (path) => call('open_in_explorer', { path }),
  readSettings: () => call('read_settings'),
  writeSettings: (input) => call('write_settings', { input }),
  takeLaunchAction: () => call('take_launch_action'),
  quitApp: () => call('quit_app'),
  windowMinimize: () => call('window_minimize'),
  windowToggleMaximize: () => call('window_toggle_maximize'),
  windowIsMaximized: () => call('window_is_maximized'),
  windowClose: () => call('window_close'),
  checkUpdate: () => call('check_update'),
  downloadUpdate: (assetUrl, expectedSize = null, version = '') =>
    call('download_update', { assetUrl, expectedSize, version }),
  cancelUpdate: () => call('cancel_update'),
  installUpdate: (filePath) => call('install_update', { filePath }),
  openReleasePage: (url) => call('open_release_page', { url }),
}

export const ARCHIVE_EXTENSIONS = ['zip', '7z', 'rar', 'iso', 'tar', 'gz', 'tgz', 'bz2', 'tbz2', 'xz', 'txz']
export const WRITABLE_FORMATS = [
  { value: 'zip', label: 'ZIP (.zip)' },
  { value: '7z', label: '7Z (.7z)' },
  { value: 'tar', label: 'TAR (.tar)' },
  { value: 'tar.gz', label: 'TAR.GZ (.tar.gz)' },
  { value: 'tar.bz2', label: 'TAR.BZ2 (.tar.bz2)' },
  { value: 'tar.xz', label: 'TAR.XZ (.tar.xz)' },
]
