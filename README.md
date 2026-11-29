# RestPulse

极轻量、跨平台（Windows & Linux）的编程休息与饮水提醒软件，基于 **Tauri v2 (Rust)** 与 **原生 HTML/CSS/JS（Apple HIG 风格）** 构建，无 Node 打包器，无 Electron 臃肿运行时。

## 核心特性

- **极轻量驻留**：启动后仅保留 Rust 托盘后端运行，空闲时内存占用极低（设置页关闭即销毁 WebView）；Release 单二进制约数 MB。
- **动态系统托盘倒计时**：64×64 抗锯齿圆环进度 + 实时数字图标（最后 1 分钟切换为秒数），悬停提示显示精确 `MM:SS`；Linux / macOS 额外在托盘旁显示实时倒计时文字。
- **全屏置顶休息大页面**：
  - 默认 **30 分钟工作 / 10 分钟休息** 循环。
  - 进入休息周期自动全屏置顶弹出 Apple 呼吸感毛玻璃页面，提示休息与饮水，并自动轮播护眼/拉伸/呼吸贴士；Windows 与 Linux X11 自动覆盖多显示器。
  - 休息结束进入新工作周期时自动关闭大页面。
- **人性化与防打断保护**：
  - 支持休息前系统通知预告（默认提前 30 秒，可调 15/30/60 秒或关闭）。
  - 默认允许「延后休息」与「跳过本次」，可在设置中开启**严格模式**（不可跳过/延后；保留紧急退出快捷键 `Ctrl+Shift+Alt+E`）。
- **默认开机自启 & 单实例**：首次运行自动注册开机自启动（`--autostart` 静默启动至托盘），重复打开自动聚焦设置窗口。

## 偏好设置窗口

左键点击（或双击）系统托盘图标，或在托盘菜单选择 **偏好设置…**：

- 自定义工作时长、休息时长、延后时长
- 严格模式开关、休息前预告通知与提前时间、自定义休息标语
- 外观主题切换（跟随系统 / 浅色 / 深色）
- 开机自启动开关
- 实时状态控制（暂停/继续、立即休息、重置周期、预览休息页面）

## 本地构建指南

### 1. Linux (Ubuntu / Debian)

安装 Tauri v2 系统依赖：

```bash
sudo apt-get update && sudo apt-get install -y \
  libwebkit2gtk-4.1-dev \
  libgtk-3-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev \
  libxdo-dev
```

运行测试与 Release 构建：

```bash
cd src-tauri
cargo test
cargo build --release
```

生成的可执行文件位于 `src-tauri/target/release/restpulse`。如需打包 `.deb` / `.AppImage` 安装包，可运行 `cargo tauri build`。

### 2. Windows

前置要求：Rust (`rustup`)、Visual Studio C++ 生成工具、系统内置 Edge WebView2（Windows 10/11 默认已安装）。

```powershell
cd src-tauri
cargo test
cargo build --release
```

生成的可执行文件位于 `src-tauri\target\release\restpulse.exe`（安装包可通过 `cargo tauri build` 生成 `.msi` / `.exe`）。

## 快捷键

- `Ctrl + Shift + Alt + E`：在严格模式休息页面下强制紧急退出当前休息阶段并恢复工作计时。
