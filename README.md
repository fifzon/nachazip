# 哪吒压缩 / NaZhaZip

**跨平台**多格式通用压缩 / 解压缩工具，支持 **Windows / Linux 桌面端**与 **Android 移动端**。

基于 **Tauri 2 + Rust** 构建，前端为原生 ES Module（无框架），支持中英双语界面、多套外观主题；桌面端支持 GitHub Releases 自动更新，移动端通过系统文件选择器（SAF）打开归档。

---

## ✨ 功能一览

### 压缩 / 解压

| 能力 | 说明 |
| --- | --- |
| 读取格式 | `.zip` `.7z` `.rar`（只读）`.iso`（只读）`.tar` `.tar.gz` `.tar.bz2` `.tar.xz` |
| 写入格式 | `.zip` `.7z` `.tar` `.tar.gz` `.tar.bz2` `.tar.xz`（RAR / ISO 仅可读取，不支持写出） |
| ZIP 加密 | WinZip AES-256（AE-2），压缩时设置密码 |
| 7z 加密 | AES-256（zesven / LZMA2） |
| 分卷压缩 | 支持分卷输出与分卷识别 |
| 覆盖策略 | 解压时可选覆盖 / 跳过 / 重命名 |
| 路径安全 | 解压路径穿越防护（safe join），防止越界写出 |
| 嵌套浏览 | 压缩包内再包含压缩包时，可直接浏览内层归档 |
| 任务取消 | 压缩 / 解压 / 校验 / 修复任务可随时取消 |

### 加密压缩包预览

- **加密 ZIP / 7z 无需密码即可打开浏览**：读取归档目录元数据列出全部条目，加密条目显示锁形标记 🔒。
- 密码只在**解压时**才需要：解压失败且后端返回密码错误时，才弹出密码输入框；输入过的密码会在本次会话中复用。
- 限制说明：
  - 7z **头部加密**（header encrypted）的归档在不输入密码时无法打开（zesven 库限制）；
  - RAR 头部加密的归档无法列出条目（rar-reader 无密码 API）。

### 校验与修复

- **完整性校验**：对压缩包执行 test，报告每个条目的错误。
- **修复**：仅在校验失败时可触发，生成 `*.repaired.zip`。
- 校验与修复结果在**同一对话框**中展示，不弹零散提示。

### 浏览与文件管理

- 双栏文件浏览器：左侧目录树 / 磁盘列表，右侧条目列表。
- 目录树自动展开到右侧路径，面包屑首项显示「根目录」。
- 快速访问：常用系统目录（桌面、文档、下载等，系统图标自动获取）。
- 条目统计：选中数量与大小实时显示在状态栏。
- 删除条目、在资源管理器中打开。
- 解压前冲突预检：目标重名 / 路径存在性检查。

### 高级功能

- **YAML 打包**：通过 YAML 清单批量定义打包任务（`bundle_from_yaml`），支持 `bundle.yml` 一键执行。
- **文件关联**（Windows）：双击压缩包用本应用打开（当前用户注册表，免管理员）。
- **右键菜单**（Windows）：资源管理器右键「压缩 / 解压」集成（可开关）。
- **系统文件选择器**（Android / iOS）：调用 `tauri-plugin-dialog` 的系统 SAF 选择归档与保存解压结果。
- **检查更新**（桌面端）：对接 GitHub Releases，支持检查、下载、取消、安装更新与打开发布页。
- **启动动作**（Windows）：支持通过文件关联 / 命令行参数传递的启动动作（如双击文件直接打开）。

### 界面与设置

- **双语界面**：中文 / English 即时切换，语言持久化到 `config.yaml`。
- **8 套外观主题**：跟随系统、深色、浅色、浅蓝、浅绿、浅红、浅青、浅橙。
- 无边框自绘窗口（最小化 / 最大化 / 关闭），窗口状态记忆。
- 设置持久化：语言、主题、压缩默认参数等保存于用户目录 `config.yaml`。

---

## 🖼️ 界面预览

> 应用图标由 `_design/logo2.png` 统一生成（exe / png / ico 全套）。

---

## 📦 下载与安装

前往 [Releases](../../releases) 下载对应平台的安装包（均以 `NaZhaZip` 开头）：

| 平台 | 文件 | 说明 |
| --- | --- | --- |
| Windows | `NaZhaZip_x.y.z_x64-setup.exe` | NSIS 安装版 |
| Windows | `NaZhaZip_x.y.z_x64_en-US.msi` | MSI 安装包 |
| Windows | `NaZhaZip_x.y.z_x64-portable.zip` | 免安装便携版（内含 `NaZhaZip.exe`） |
| Linux | `NaZhaZip_x.y.z_amd64.AppImage` | 免安装单文件运行 |
| Linux | `NaZhaZip_x.y.z_amd64.deb` | Debian / Ubuntu 安装包 |
| Android | `NaZhaZip_x.y.z_android.apk` | 移动端安装包（arm64-v8a / armeabi-v7a / x86_64） |

> 当前版本：**0.1.1**。桌面端「关于 → 检查更新」可自动检测新版本。

---

## 🛠️ 从源码构建

### 环境要求

- [Rust](https://rustup.rs/)（rust-version ≥ 1.88）
- [Node.js](https://nodejs.org/) + pnpm 9（或 npm）
- 桌面端系统依赖：Windows 10/11；Linux 需 `libwebkit2gtk-4.1-dev`、`libgtk-3-dev`、`libayatana-appindicator3-dev` 等（详见 `.github/workflows/release.yml`）
- Android 构建：JDK 17、Android SDK / NDK，以及 Rust targets `aarch64-linux-android`、`armv7-linux-androideabi`、`x86_64-linux-android`

### 开发运行

```bash
cd tauri_project

# 前端依赖
pnpm install

# 启动桌面开发模式（Vite + Tauri 热更新）
pnpm run tauri dev
```

### 生产构建

```bash
cd tauri_project

pnpm run build         # 前端构建（dist/）
pnpm run tauri build   # 桌面安装包（workspace 根目录 target/release/bundle/）

# Android（排除 32 位 x86；crc64fast 不支持 i686-linux-android）
pnpm run tauri android init
pnpm run tauri android build --target aarch64 --target armv7 --target x86_64
```

### 仅测试后端

```bash
cd tauri_project/src-tauri
cargo test -- --test-threads=1   # split.rs 有临时文件竞争，需串行跑测试
```

---

## 🏗️ 项目结构

```
sayhi_zip/
├── tauri_project/          # 主应用
│   ├── src/                # 前端（原生 ES Module）
│   │   ├── main.js         # 入口
│   │   ├── state.js        # 全局状态单例
│   │   ├── browser.js      # 浏览 / 导航 / 归档打开流程
│   │   ├── render.js       # 渲染（字符串模板）
│   │   ├── events.js       # 全局事件委托（data-action 协议）
│   │   ├── tasks.js        # 压缩 / 解压 / 校验 / 修复流程
│   │   ├── dialogs.js      # 弹层（密码 / 设置 / 关于等）
│   │   ├── api.js          # invoke 桥接
│   │   ├── runtime.js      # 对话框 / 忙碌守卫
│   │   └── i18n.js         # 中英双语字典（331 键 × 2）
│   ├── src-tauri/          # Rust 后端
│   │   ├── main.rs         # 桌面入口
│   │   ├── lib.rs          # 跨平台 run()（mobile_entry_point，注册 37 个命令）
│   │   ├── commands.rs     # 全部 Tauri 命令
│   │   ├── engine/         # 9 个格式引擎 + EngineFactory
│   │   ├── service/        # decompress / compress / bundle 服务层
│   │   ├── config/         # settings（config.yaml 持久化）
│   │   ├── gen/android/    # Android Gradle 工程（3 个 ABI）
│   │   └── updater.rs      # GitHub Releases 更新器
│   └── .github/workflows/  # tag 触发的跨平台 Release CI
├── gpui_project/           # GPUI 原生 UI 实验项目（备用实现）
├── docs/
│   └── 应用分析与优化方案.md  # 应用功能与优化分析文档
└── _design/
    └── logo2.png           # 唯一图标源（512×512 RGBA）
```

---

## 🔌 命令接口（37 个）

后端通过 `#[tauri::command]` 暴露，前端 `invoke` 调用，返回统一的 `CommandResult`（`ok` / `err`）。

**归档操作**：`list_archive` · `list_nested_archive` · `extract_archive` · `compress_archive` · `delete_entries` · `test_archive` · `repair_archive` · `bundle_archive` · `bundle_from_yaml`

**格式探测**：`detect_format` · `is_split_volume`

**安全预检**：`check_extract_conflicts` · `path_exists`

**统计与图标**：`source_stats` · `get_system_icons`

**任务控制**：`cancel_task`

**文件系统**：`read_dir` · `list_roots` · `open_file_dialog` · `open_folder_dialog` · `save_file_dialog` · `write_text_file` · `open_in_explorer`

**设置**：`read_settings` · `write_settings`

**启动动作**：`take_launch_action`

**窗口控制**：`quit_app` · `window_minimize` · `window_toggle_maximize` · `window_is_maximized` · `window_close`

**更新器**：`check_update` · `download_update` · `cancel_update` · `install_update` · `open_release_page`

---

## ❓ 常见问题

**Q：支持哪些平台？**
A：Windows（x64）、Linux（x64）与 Android（arm64-v8a / armeabi-v7a / x86_64）；三者由同一套 Rust 核心与前端驱动，CI 在 `v*.*.*` tag 时自动构建并发布全部平台产物。文件关联与右键菜单仅 Windows 提供，Android 使用系统 SAF 文件选择器。

**Q：加密压缩包为什么不用输密码就能看？**
A：应用只读取归档的目录元数据（文件名、大小、加密标记），不解密内容。实际解压时才需要密码。

**Q：为什么 7z 头部加密的包打不开？**
A：zesven 库的限制——头部加密的 7z 不输入密码无法解析目录，此时会提示输入密码。

**Q：RAR 文件能解压吗？**
A：RAR 仅支持**读取 / 浏览**，不支持写出 RAR 格式（RAR 压缩算法闭源）。普通（非头部加密）RAR 可正常列出条目并解压。

**Q：ISO 镜像能打开和解压吗？**
A：支持 ISO 9660 镜像（含 Joliet / Rock Ridge 扩展）的**只读**浏览、整包或选中条目解压与完整性测试；不支持写入 ISO 或删除条目，也不支持 UDF 镜像。ISO 不入文件关联，可从「打开压缩包」对话框选择。

**Q：修复功能为什么是灰色的？**
A：修复只在校验失败时可用——先点「校验」，失败后才能修复，修复结果为 `*.repaired.zip`。

---

## 📄 许可

本项目采用 **GPL-3.0-or-later** 许可证，详见 [LICENSE](LICENSE)。

第三方依赖各自遵循其许可证（zip、zesven、tar、flate2、bzip2、xz2、rar-reader、hadris-iso、tauri 等；hadris-iso 为 MIT，与 GPL v3 兼容）。
