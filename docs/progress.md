# 开发进度

## M0 · 技术可行性验证

验证日期为 2026-12-01。Windows 的真实音乐目录固定为 `E:\音乐`。Android 按本次约定先验模拟器，实体手机与耳机单列补验。可运行的 Windows x64 程序位于 `target/release/Weiwan.exe`（18.38 MiB）。Android 两份开发签名 Release 包位于 `apps/android/build/outputs/m0/`，arm64-v8a 为 19.35 MiB，x86_64 为 20.35 MiB。

| 验收项 | 记录 |
| --- | --- |
| Windows 应用 | Release `Weiwan.exe` 实际读到 62 首；通过 UI Automation 读取“62 首歌曲”，依次触发静音、播放全部、暂停、恢复、下一首和暂停。 |
| 桌面 UI 与资源 | 虚拟列表及按行虚拟化的专辑网格；后台按需读取内嵌或同目录封面。10,000 首、1,257 张专辑比较了软件与 FemtoVG 渲染器。默认软件渲染，测量口径和数值见 [性能基线](performance.md)。 |
| Windows 音频 | 44.1 / 48 / 96 kHz 以 48 kHz 系统格式输出。真实 NVIDIA 与 Realtek 端点之间切换并恢复成功。MP3、FLAC、AAC-LC、ALAC、WAV、Vorbis 样本均已播放。Opus、HE-AAC 限制见 [音频记录](decisions/windows-audio-m0.md)。 |
| 共享扫描 | Windows 与 Android 共用扫描器，探测容器并提取歌名、歌手、专辑、时长。集成测试覆盖 Unicode、大小写扩展名、扩展名与内容不符、侧车匹配、空目录、损坏文件和根目录不可访问。 |
| Android 权限与媒体会话 | x86_64 模拟器实测 API 29 的运行时读取权限、API 34 的所有文件访问权限。API 29 撤权后重新授权可恢复列表。API 34 验证锁屏、销毁 Activity 后切歌及从媒体卡恢复界面。详见 [Android 集成与设备记录](decisions/android-m0.md)。 |
| Android 界面 | 旧系统中文字形回退已修复。API 29 使用 Fcitx5，API 34 使用 Gboard，均从拼音候选提交“你好”并筛出对应歌曲。API 34 还测了深色、130% 字号、返回键与返回手势。 |
| Android 万项队列 | Rust 持有逻辑队列，Media3 维护至多 65 个相邻项。API 34 Release 两组各测三次，首次播放中位数从 1,092 ms 降到 296 ms，进程 PSS 从 116,078 KiB 降到 73,685 KiB。Activity 销毁后连续发送 70 次下一首、48 次上一首，正反向均成功跨越窗口边界，落在第 23 项继续播放。[万项媒体会话](decisions/android-m0.md#万项媒体会话) |
| 工程与许可 | [模块图](architecture.md)、[框架和依赖决策](decisions/m0-architecture.md)、[界面规范](ui-spec.md)。两端可从“关于”进入官方 AboutSlint。 |

### 截图与交互自查

共 108 张 Gallery 图，覆盖 M0 已实现界面和组件。桌面 10 个场景 × 4 组尺寸/倍率 × 双主题；手机 6 个场景 × 2 组尺寸/倍率 × 双主题；另有焦点、悬停、按下、拖动四张交互图。每次保存时核对逻辑尺寸 × 倍率与 PNG 实际宽高。整批离屏生成退出码为 0，抽查 14 个父、子进程，用户桌面主窗口数为 0。原生性能测试另用后台私有桌面。

| UI 规范 §11.3 | 本阶段检查结果 |
| --- | --- |
| 1–3，排版与字形 | 检查了中日文、emoji、超长标题省略、表头与行数据对齐；修复首轮发现的组件截图尺寸和搜索框对齐。 |
| 4–7，颜色与布局 | 检查主按钮数量、图标、浅深主题、留白、分隔线；六类 UI Lint 检查通过。 |
| 8–10，状态 | 已检查当前播放、扫描、空库、无搜索结果、目录不可读、深色背景及基础组件输入状态。缺失歌曲徽标与多选行属 M1 页面验收。 |
| 11–12，窄屏与文案 | 桌面 860×560 和手机 360×780 完成矩阵；检查了桌面播放栏、窄栏、中文术语和长文本。 |

[桌面歌曲](screenshots/m0/desktop-songs-light-1200x760@1.png) · [窄屏深色专辑](screenshots/m0/desktop-albums-dark-860x560@1.png) · [API 29 中文搜索](screenshots/m0/android-api29-pinyin-search.png) · [API 34 深色与字体缩放](screenshots/m0/android-api34-dark-font130.png)

### 复验

[运行说明](../README.md) 包含 Windows、Android、Gallery 和 Lint 命令。音频专项复验含真实设备切换步骤，Android 记录区分运行包、模拟器、实机与待验场景。

Windows 工作区执行 `cargo test --locked --release --workspace`，5 项定向自动化测试通过。`cargo fmt --all -- --check`、`tools/ui-lint.ps1`、两个 Windows Release 入口的构建均通过。

### 阶段结论与下一步

Windows 和 Android 模拟器上的 M0 验证完成，阶段停在此处。Android 系统媒体键的分发已验证；实体耳机、厂商后台策略、真机锁屏 60 分钟与长播稳定性按约定留待补验。API 34 的辅助技术树只暴露原生容器，TalkBack 下的组件语义需另行补足。Windows Opus 与 HE-AAC 的格式边界见音频 ADR。

下一阶段为 M1 Windows 可用 MVP，需在阶段报告确认后启动。
