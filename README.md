# 灵动岛（Windows Dynamic Island · v2.1 Rust 低功耗原生版）

一块悬浮在桌面边缘的原生灵动胶囊——**v2.1.0** 使用 **纯 Rust + Win32 + DirectComposition + Direct2D + DirectWrite + D3D11** 从零原生重构，专为**低性能轻薄本、核显设备与电池续航场景**打造极致低功耗体验。

它始终置顶、不占任务栏、不进 Alt+Tab、**无系统托盘图标**，岛外区域完全跨进程点击穿透；提供近黑经典 / 磨砂毛玻璃 / 液态玻璃三套主题（Apple Liquid Glass 高光反光与连续 Squircle 圆角）、8 向停靠零闪烁甩动吸附、触屏专项手势、岛内完整 **5 分区菜单设置**，并集成**按需剪贴板翻译（5 接口源）**、**WASAPI + 离线 Whisper 实时系统音频字幕翻译（右下角拖拽调窗）**与**原生 Media Foundation 多摄像头画中画（热切换 + 8 向自适应拖拽调窗）**。

> 旧版 C# / .NET 8 正式版归档保留在 [`v2.0.0`](https://github.com/HUXUANCHENG666/windows-dynamic-island/releases/tag/v2.0.0) 标签与 Release。

---

## 实测性能与体积对比（v2.1 Rust 原生版 vs v2.0 C# 版）

| 指标 | C# / .NET 8 WPF（v2.0） | Rust 原生 DirectComposition（v2.1） | 提升幅度 |
| --- | --- | --- | --- |
| **发布体积** | ~106 MB（含 .NET 运行库与解压缓存） | **0.71 MB（726 KB）原生 `.exe`**（完整版按需附带 Whisper `runtimes/`） | **主程序缩小 ~146×** |
| **静置内存（WorkingSet）** | ~280 MB（CLR + WPF + DirectX 桥接） | **~57.5 MB**（含 RTX 3080 驱动映射；纯核显本约 20–30 MB） | **降低 ~5×** |
| **静置 CPU（6 秒实测）** | ~1–3%（含后台轮询） | **0.000%（经典黑 & 磨砂毛玻璃均实测 0.0000s CPU）** | **近乎零唤醒** |
| **启动速度** | 首次需解压单文件运行库（数秒） | **毫秒级冷启动**（零运行时依赖、零解压） | **即点即开** |

---

## 低功耗架构核心优化

1. **真事件驱动主循环（`MsgWaitForMultipleObjectsEx`）**：
   - 动画静止后由 `PowerGovernor` 精确计算下一次唤醒时间；纯胶囊态直接 `INFINITE` 深度休眠，时钟胶囊精确按整分钟边界唤醒（每分钟仅醒 1 次），静置 CPU 实测 **0.000%**。
2. **自适应功耗调度器（`PowerGovernor`）**：
   - 自动检测显卡类型（核显 / 独显 / 软件渲染）、电池供电状态与 Windows 省电模式，在 **极省电 Eco（≤30fps） / 核显均衡（60fps） / 高画质（90fps）** 间动态切换，也可在岛内「功耗」页手动锁定。
   - 双显卡笔记本优先绑定承载目标显示器的集成核显（避免无故唤醒独显耗电）。
3. **裁剪区 + 脏矩形感知零回读 GPU 玻璃管线**：
   - `GpuBackdropEngine` 仅在启用磨砂/液态玻璃时按需懒初始化（经典黑模式不加载 `d3dcompiler_47.dll`、不建桌面复制）。
   - 使用 DXGI Desktop Duplication 的 `CopySubresourceRegion` 仅拷贝岛体下方极小区域（~1 MB 显存，而非整块 2K/4K 屏），自动跳过纯鼠标移动帧（`LastPresentTime == 0`）与未覆盖岛体的脏矩形（`GetFrameDirtyRects` / `GetFrameMoveRects`）。
4. **全链路零空转系统服务**：
   - **系统监控**：严格懒采样，无后台线程，仅在监控文字当前可见于屏幕时通过 `GetSystemTimes` / `GlobalMemoryStatusEx` / `GetIfTable2` 采样。
   - **媒体与通知**：WinRT SMTC 与 `UserNotificationListener` 均采用事件回调 + `Condvar` 无限期挂起；WinEvent 遮挡钩子过滤后台窗口风暴并做原子合并。
   - **配置向后兼容**：直接读写 `%AppData%\DynamicIsland\settings.json`，并通过 `serde(flatten)` 完整保留 v2 配置中的翻译密钥等扩展字段，切换版本零丢失。

---

## 下载和运行

- **系统要求**：64 位 **Windows 10 版本 2004（19041）或 Windows 11**
- **零依赖运行**：前往 [Releases](https://github.com/HUXUANCHENG666/windows-dynamic-island/releases) 下载：
  - **完整版（`DynamicIsland-win-x64.zip`）**：含 726 KB 主程序 + `runtimes/`（CPU & Vulkan Whisper 离线字幕引擎），开箱即用全部功能；
  - **极简单文件版（`DynamicIsland-lite-win-x64.zip`）**：仅含 726 KB 单 `.exe`（无需离线实时字幕时的最小体积选择，剪贴板翻译与多摄像头等其余功能全部可用）。
- **命令行触发**（复用单实例）：
  ```powershell
  DynamicIsland.exe --toast "标题" "正文"
  DynamicIsland.exe --timer stopwatch
  DynamicIsland.exe --timer 25
  ```
  不带参数再次运行会直接展开当前灵动岛（隐身小点状态下呼出岛内菜单）。

---

## 交互与手势速查（鼠标 + 触屏）

| 操作方式 | 效果 |
| --- | --- |
| **鼠标悬停 / 触屏轻点胶囊** | 物理弹簧展开卡片；鼠标移开自动收起，触屏再点空白区或岛外任意处自动收起 |
| **展开卡片空白区双击** | 在**播放 / 计时卡片**与**原主界面（监控 + 时钟 + 快捷工具）**间互切并记忆 |
| **右键 / 长按 420ms / 点击 `···`** | 从灵动岛本体展开与当前主题同步的 5 分区「**菜单设置**」（`外观` / `工具` / `翻译` / `隐私` / `功耗`），顶栏内置 **`完全关闭`** |
| **按住拖动 / 甩出** | 惯性抛投弹性吸附到工作区 8 个停靠位（避让任务栏），左右边缘自动切竖排布局 |
| **悬停滚轮** | 精细调节系统音量（±4%）；列表/菜单/实时字幕模式保留平滑滚动 |
| **复制外文 / 中文** | 零网络请求弹出「立即翻译」邀请卡，确认后经纯原生 WinHTTP 翻译（支持 MyMemory / OpenAI 兼容 / Libre / Azure / DeepL + 256 条 LRU 缓存） |
| **实时字幕右下角抓手** | 手动拖拽自由调节字幕窗口宽高（380–1120 × 150–560 DIP）并自动持久化，彻底无预设尺寸冲突 |
| **拖入文件 / 文件夹** | 自动展开**文件暂存托盘**（最多 24 项，一键复制全部或单项） |
| **触屏轻扫** | 展开态朝停靠边缘快扫立即收起；媒体卡左右快扫切歌 |

---

## 全功能一览（Phase 1 + Phase 2 全部完成）

- **低功耗核心与 Apple 视觉引擎**：
  - DirectComposition + Direct2D + Apple Liquid Glass HLSL 零回读三套主题、连续 Squircle 圆角与 `CreatePolygonRgn` 跨进程精准穿透、`PowerGovernor` 功耗调度、8 向停靠与零闪烁物理甩动、鼠标+触屏全手势。
- **媒体、监控与效率工具**：
  - SMTC 多会话媒体与纯矢量控制图标 + 专辑主色提取、懒采样系统监控 + 4 种空闲胶囊形态、秒表/专注倒计时、音量/电池/系统通知中心、全屏与应用隐身避让、OLE 文件暂存托盘、纯内存 20 条剪贴板历史（含一键 `译`）、无托盘 5 分区岛内完整设置（含 6 项快捷工具自定义显隐与排序）。
- **按需翻译与摄像头画中画（未开启时 0 MB 内存、0% CPU）**：
  - **剪贴板翻译**：纯 Windows 原生 WinHTTP 实现 5 种接口源（MyMemory / OpenAI 兼容 / LibreTranslate / Azure F0 / DeepL），零第三方 HTTP/TLS 依赖；岛内「翻译」页支持直接点击输入、Ctrl+V 或右侧「粘贴」配置密钥并复用 v2 `settings.json`。
  - **实时系统音频字幕翻译**：WASAPI Loopback 系统内录 + 能量门限 VAD + 首次使用时按需下载离线语音模型（优先国内 `hf-mirror.com` 镜像，支持随时无崩溃取消）+ 按需动态加载 `runtimes/` 下的 `whisper.dll`（高画质优先 Vulkan GPU，均衡/省电优先 CPU），停止时立刻 `whisper_free` 释放全部模型内存；支持右下角手动拖拽调节字幕窗口大小。
  - **原生摄像头画中画**：纯 Windows Media Foundation（`IMFSourceReader`）零额外依赖采集，支持**多摄像头一键热切换与设备记忆**、**四向自适应抓手手动拖拽调节画中画大小（220–960 × 160–640 DIP）**、等比居中裁切、镜像开关、按功耗档位自动限帧（Eco 15fps / 均衡 25fps / 高画质 30fps），关闭/切屏/隐身/全屏/退出时立刻释放摄像头硬件并熄灭指示灯。

---

## 工作区结构与编译

```text
crates/
├── island-core/   # 纯 Rust 无 Win32 依赖核心库（物理弹簧、功耗调度、状态机、手势、布局、存储）
└── island-app/    # 原生 Win32 + DirectComposition + Direct2D + D3D11 + WinRT 桌面应用
assets/            # 应用图标与 Per-Monitor DPI v2 清单
```

需要 [Rust Stable 工具链](https://rustup.rs/)（MSVC 目标 `x86_64-pc-windows-msvc`）：

```powershell
# 运行全工作区单元测试
cargo test --workspace

# 构建 LTO 极致体积优化 Release（主程序输出 ~726 KB）
cargo build --release -p island-app
# 产物路径：target/release/DynamicIsland.exe
```
