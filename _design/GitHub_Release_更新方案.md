# SayHi Zip — 基于 GitHub Releases 的软件更新方案

> 适用范围：`tauri_project`（Tauri 2 桌面端）
> 当前状态：阶段一已实现（检查更新、资产匹配、进度下载、启动安装、关于对话框交互）

## 1. 目标与原则

- **零自建后端**：直接以 GitHub Releases 作为版本源与分发 CDN，仓库即可管理全部发布资产。
- **手动触发为主**：仅在「关于 SayHi Zip」中检查/下载，不做后台静默轮询，避免 GitHub 未认证 API 60 次/小时/IO 的限流与隐私顾虑。
- **安全优先**：仅 HTTPS、仅 GitHub 官方域、按平台/架构匹配资产、校验文件大小与落盘路径；不执行来自任意 URL 的程序。
- **失败可降级**：网络不可达、API 限流、缺少匹配资产时给出明确提示，并提供「前往发布页」让用户在浏览器手动下载。

## 2. 发布约定

### 2.1 版本与标签

- 版本号取自 `src-tauri/Cargo.toml` 的 `version`（编译期 `env!("CARGO_PKG_VERSION")`），遵循 SemVer `MAJOR.MINOR.PATCH`。
- Release 标签格式：`vX.Y.Z`（如 `v0.4.0`）；客户端比较时去掉前导 `v`/`V`，用 `semver` 比较；非标准两位版本（如 `v0.4`）回退到数值段比较。
- `/releases/latest` 天然排除 `draft` 与 `prerelease`；客户端仍二次校验，不把预发布推送给稳定版用户。

### 2.2 资产命名

Tauri 打包产物建议统一命名（actions 中重命名上传）：

| 平台/架构 | 文件示例 | 说明 |
| --- | --- | --- |
| Windows x64 | `SayHi_Zip_0.4.0_x64-setup.exe` | NSIS 安装包，优先推荐 |
| Windows x64 | `SayHi_Zip_0.4.0_x64.msi` | MSI 安装包，次选 |
| Windows x64 | `SayHi_Zip_0.4.0_x64-portable.zip` | 便携包，兜底 |
| Windows ARM64 | `SayHi_Zip_0.4.0_aarch64-setup.exe` | 按架构区分 |
| macOS | `SayHi_Zip_0.4.0_aarch64.dmg` | |
| Linux | `SayHi_Zip_0.4.0_amd64.AppImage` | |

排除 `latest.json`、`*.sha256`、`*.sig` 等元数据文件，不作为安装资产。客户端的 `asset_score()` 按「操作系统匹配 → 架构匹配 → 安装器类型优先级（NSIS exe > MSI > 便携 exe > zip）」打分选最优资产。

### 2.3 仓库配置

客户端常量位于 `src-tauri/src/utils/updater.rs` 顶部：

```rust
pub const GITHUB_REPO: &str = match option_env!("SAYHI_GITHUB_REPO") {
    Some(repo) if !repo.is_empty() => repo,
    _ => "fifzon/nachazip", // 发布前改为真实仓库
};
```

构建时可用环境变量覆盖，无需改代码：

```powershell
$env:SAYHI_GITHUB_REPO = "fifzon/nachazip"
npm run tauri build
```

## 3. 客户端流程

```
打开「关于 SayHi Zip」
   └─ 自动调用 check_update()
        ├─ GET https://api.github.com/repos/{owner}/{repo}/releases/latest
        ├─ 解析 tag_name / html_url / published_at / body / assets[]
        ├─ 过滤 draft/prerelease，选择当前 OS/Arch 最佳 asset
        ├─ semver 比较最新与当前版本 → update_available
        └─ 返回 UpdateInfo
             ├─ 已是最新：显示「当前已是最新版本」
             ├─ 有新版本：显示版本号、发布时间、Release Notes、「下载并更新」/「前往发布页」
             └─ 失败：显示错误原因 + 「前往发布页」

点击「下载并更新」
   └─ download_update(asset_url, expected_size, version)（spawn_blocking，不阻塞 UI）
        ├─ 域名白名单校验（仅 https://github.com/ 与 https://objects.githubusercontent.com/）
        ├─ 流式下载至 %LOCALAPPDATA%\SayHi Zip\updates\<安全文件名>
        ├─ 每 64KB 触发一次 update-progress 事件 → 关于对话框进度条原地更新
        ├─ 每块检查取消标志；取消时删除半成品
        └─ 按 GitHub asset.size 校验文件大小（不符则删除并报错）

点击「立即安装」
   └─ install_update(file_path)
        ├─ 校验文件真实存在于更新目录（拒绝任意路径执行）
        ├─ .exe / .msi：启动安装程序，前端约 600ms 后退出应用以便替换文件
        └─ .zip / 无法自动安装：打开更新目录，提示解压替换
```

## 4. 已实现的接口

### 后端命令（`commands.rs`）

| 命令 | 入参 | 返回 | 说明 |
| --- | --- | --- | --- |
| `check_update` | 无 | `CommandResult<UpdateInfo>` | 查询最新稳定版并比较 |
| `download_update` | `assetUrl, expectedSize?, version` | `Result<CommandResult<DownloadedUpdate>, String>` | 异步流式下载，推送 `update-progress` |
| `cancel_update` | 无 | `CommandResult<bool>` | 置位 `TauriState.update_cancel` |
| `install_update` | `filePath` | `CommandResult<String>` | 启动安装器或打开目录 |
| `open_release_page` | `url` | `CommandResult<bool>` | 系统默认浏览器打开 GitHub 发布页 |

事件：`update-progress` → `{ downloaded, total, percent }`。

### 前端模块

- `src/api.js`：封装上述 5 个命令。
- `src/updater.js`：更新状态机（checking / uptodate / available / downloading / downloaded / error）、进度应用、安装与退出。
- `src/dialogs.js`：`type: 'about'` 对话框，展示版本信息、技术栈、更新状态与操作按钮。
- `src/events.js`：`showAbout()` 打开对话框后自动检查；`about-*` 动作分发。
- `src/main.js`：监听 `update-progress`，调用 `applyUpdateProgress()` 原地刷新进度条。
- `src/state.js`：`state.about` 与 `updateAboutProgressDom()`。

## 5. 安全设计

1. **传输层**：强制 HTTPS（ureq + 系统 TLS/Schannel），设置 User-Agent，超时 10s（API）/ 30s（下载）。
2. **来源白名单**：下载 URL 仅允许 `https://github.com/` 与 `https://objects.githubusercontent.com/`；发布页 URL 仅允许 `https://github.com/`。
3. **文件完整性**：比对 GitHub 资产 `size`，下载超出/不足立即删除；文件名白名单字符化，防止路径穿越。
4. **执行边界**：`install_update` 要求目标文件 `canonicalize()` 后位于 `%LOCALAPPDATA%\SayHi Zip\updates` 目录内。
5. **后续加强（阶段二）**：在 Release 中附带 `SHA256SUMS.txt` 或 `latest.json` + minisign 签名，下载后先校验 SHA256/签名再执行；生产签名证书对安装包进行 Authenticode 签名，降低 Windows SmartScreen 拦截。

## 6. 发布流程（GitHub Actions 示例）

```yaml
name: Release
on:
  push:
    tags: ['v*']
permissions:
  contents: write
jobs:
  build:
    strategy:
      matrix:
        include:
          - os: windows-latest
            args: '--bundles nsis,portable'
    runs-on: ${{ matrix.os }}
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - uses: actions/setup-node@v4
        with: { node-version: 20 }
      - run: npm ci
        working-directory: tauri_project
      - name: Build Tauri
        working-directory: tauri_project
        env:
          SAYHI_GITHUB_REPO: ${{ github.repository }}
        run: npm run tauri build -- ${{ matrix.args }}
      - uses: softprops/action-gh-release@v2
        with:
          generate_release_notes: true
          files: |
            tauri_project/src-tauri/target/release/bundle/nsis/*.exe
            tauri_project/src-tauri/target/release/bundle/portable/*.zip
```

手动发布亦可使用 GitHub CLI：

```powershell
gh release create v0.4.0 `
  "SayHi_Zip_0.4.0_x64-setup.exe" `
  "SayHi_Zip_0.4.0_x64-portable.zip" `
  --title "SayHi Zip 0.4.0" --generate-notes
```

发布检查清单：

- [ ] `src-tauri/Cargo.toml` 版本号与 tag 一致，且已打 tag 推送
- [ ] 安装包资产命名含 OS/架构与 `setup`/`portable` 标识
- [ ] Release 为 latest（非 draft / pre-release）
- [ ] Release Notes 写明变更内容
- [ ] 在旧版本客户端打开「关于 SayHi Zip」实测检查、下载与安装

## 7. 已知限制与演进路线

| 阶段 | 内容 | 状态 |
| --- | --- | --- |
| 一 | GitHub Releases API 检查、平台资产选择、进度下载、启动安装、关于对话框 | ✅ 已实现 |
| 二 | `SHA256SUMS.txt` / minisign 签名校验；便携包自动替换（辅助脚本等待进程退出后覆盖并重启）；启动可选自动检查（带每日缓存） | 待实施 |
| 三 | 迁移/兼容官方 `tauri-plugin-updater` + `latest.json` 签名清单，使用官方差量更新与回滚机制 | 待评估 |

限制说明：Windows 下若安装器需要覆盖正在运行的程序，应用会在启动安装器约 600ms 后退出；若因权限或占用导致替换失败，用户可从「前往发布页」手动安装。便携包解压替换需用户手动完成。
