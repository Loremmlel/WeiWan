# 未完（Weiwan）｜轻量级本地音乐播放器需求与实施规格

> 文档版本：**v1.2（定稿）** · 2026-12-01（基于 v1.1 审阅修订，全部产品决策已确认）  
> 配套文档：**《未完_Weiwan_UI_UX规范_v1.2.md》**——UI/UX 的唯一规范来源，与本文同等效力；本文第 4 节只是摘要。两者冲突时，交互/视觉以 UI 规范为准，功能范围与优先级以本文为准。  
> 目标平台：Windows 10/11（x64）与 Android（优先 arm64，Android 8.0/API 26 及以上；个人自用侧载分发，不上架 Google Play 商店）  
> 自用验收：用户实际使用 Android 17 手机。日常从 Android 14 或 16 中选一台模拟器，真机专项用用户自己的手机。所有平台的单个测试从开始到结束最多 3 分钟。
> 文档用途：交给编码 Agent 作为需求、架构约束、开发计划和验收依据。  
> 优先级：P0 必须完成；P1 下一阶段；P2 后续可选。  
> 产品名与仓库名已确定：未完（Weiwan）/ `weiwan`；Sage Paper / Sage Ink 仅为 UI 主题名。

## v1.2 变更摘要

| # | 类型 | 位置 | 变更 |
| --- | --- | --- | --- |
| 1 | 更正 | FR-01 / FR-02 / FR-06 | Android 仅靠 MediaStore + `READ_MEDIA_AUDIO` **读不到同目录 `.lrc` 和 `cover.jpg`**。明确项目为**个人自用、不上架应用商店**，P0 采用**所有文件访问权限（API 30+ `MANAGE_EXTERNAL_STORAGE` / ≤29 `READ_EXTERNAL_STORAGE`）+ 本地目录路径直读**，可直接扫描 `/storage/emulated/0/Music`、`/storage/emulated/0/音乐` 等公共目录并读取同目录歌词与封面；Rust 核心与 Windows 共用文件系统扫描逻辑，SAF 降为 P1 备选，移除 P0 MediaStore 扫描。 |
| 2 | 新增 | 1.4 | 明确**播放队列与播放状态的权威归属**：Rust 核心是逻辑队列与持久化权威；Android 上 ExoPlayer 持有队列镜像，以便无 UI 时通知栏/蓝牙仍可切歌。Rust 核心为进程级单例，不依附 Activity。 |
| 3 | 更正 | FR-04 | v1.1 把“顺序/列表循环/单曲循环/随机”混为一组模式；改为**随机（开/关）× 循环（关/列表/单曲）**两个独立维度，并完整定义队列语义。 |
| 4 | 更正 | FR-04 | “无损切歌”是用词错误，改为“自动切歌与容错”；“无缝衔接”统一称 Gapless。 |
| 5 | 细化 | 1.1 / FR-07 | Windows 共享模式输出需要**重采样**；CPAL 不会自动跟随默认设备切换；Symphonia 已知缺 Opus 与 HE-AAC 解码（M0 复核）。WASAPI 独占模式移至 P2，删去 FR-07 中“设备独占失败”。 |
| 6 | 更正 | FR-04 / FR-08 | Android 不提供应用内音量滑块，使用系统媒体音量；应用内音量仅 Windows。Android P0 锁定竖屏。 |
| 7 | 新增 | FR-02 / 第 6 节 | 专辑/歌手分组规则、多歌手拆分与例外名单、排序键、合辑判定、中文标签乱码（GBK 按 Latin-1 存储）修复。数据模型补充 `LibraryRoot`、`QueueItem`、`PlayEvent`、`Setting` 等。 |
| 8 | 更正 | FR-01 / M3 | 厘清增量扫描范围：P0 = 按定位+大小+修改时间的增量与缺失标记、手动重新定位；M3 = 基于指纹的自动移动识别。 |
| 9 | 更正 | FR-09 | “主题缩放”含义不明，拆为“主题（浅色/深色/跟随系统，默认跟随系统）”与“界面缩放”；P0 只跟随系统 DPI，应用内缩放移至 P2。 |
| 10 | 新增 | FR-09 / UI 规范 | **未实现功能不显示占位入口**（P0 不显示在线服务设置）。 |
| 11 | 更正 | 4.3 | v1.1 的 Android 底部导航把“正在播放”作为第四个 Tab，与迷你播放器/全屏播放页重复；改为 3 个 Tab + 迷你播放器。补齐“收藏/最近播放”在两端的位置。 |
| 12 | 新增 | FR-07 | Windows 关闭按钮默认**隐藏到托盘并继续播放**（可改为退出）；新增单实例、窗口标题、窗口状态记忆、便携模式数据目录。 |
| 13 | 新增 | UI 规范 | UI/UX 拆分为独立规范并大幅细化：色板对比度修正（`muted` 原值对比度 4.07 不达标）、深色主题 Sage Ink（P0）、字体、组件状态、页面线框、交互语义、文案术语、截图验收与 UI Lint。 |
| 14 | 新增 | NFR | 启动时间、扫描吞吐、滚动帧率、封面内存目标；UI 截图验收工具（UI Gallery）。 |
| 15 | 新增 | M0 | 增加 Slint Android 关键验证项：返回键、输入法、安全区、系统字体缩放、Activity 重建后 Rust 状态保持、万首队列下的 MediaSession 表现。 |
| 16 | 新增 | 1.1 / FR-10 | 明确许可证：**项目源码 MIT + Slint Royalty-Free License（“关于”页嵌入 `AboutSlint`）**；界面语言 P0 仅简体中文，全部文案走 `@tr()` 保留国际化接口。 |

## 项目命名与工程标识（已确定）

| 项目 | 固定值 | 适用位置 |
| --- | --- | --- |
| 中文产品名 | **未完** | 应用显示名、中文 README、界面标题、发布介绍 |
| 英文产品名 | **Weiwan** | 英文 README、英文界面与发布资料 |
| GitHub 仓库名 | **`weiwan`** | 远程仓库名称；仓库所属用户名或组织由实际账号决定 |
| 项目根目录 | **`weiwan/`** | 本地检出目录及工程结构 |
| Rust 包前缀 | **`weiwan-`** | 例如 `weiwan-domain`、`weiwan-library`、`weiwan-lyrics`、`weiwan-app`；Rust crate 引用时按规则使用下划线 |
| Windows 可执行程序 | **`Weiwan.exe`** | Release 可执行文件及安装/打包名称 |
| Android 应用显示名 | **未完** | 启动器、系统通知及媒体会话的应用标识 |
| Android Application ID | **`app.weiwan.player`** | Gradle `applicationId` 与应用身份；发布前须确认标识唯一且可长期持有 |
| 默认 UI 主题 | **Sage Paper**（浅色）/ **Sage Ink**（深色） | 主题名，不作为产品名 |

**命名执行规则：** Agent 不要重新征集或自动生成产品名、仓库名、应用显示名。仓库中的 README、元数据、编译产物、测试标题、Android manifest/Gradle 配置、Windows 标题栏与构建脚本都必须使用上述约定。**Sage Paper / Sage Ink** 只表示界面主题，不能用作产品名称、仓库名称或主程序名称。不要为了命名新增远程仓库或发布应用；是否推送/发布由用户单独授权。

## 0. 产品定义与不可违背的原则

### 0.1 目标
开发一款**纯本地、离线优先、低资源占用、跨 Windows 与 Android 的个人音乐播放器**。它具备现代音乐软件的易用性，同时不依赖任何音乐平台账户、会员、广告或云端曲库决定本地文件能否播放。

主要用户场景：用户自行保存 MP3/FLAC 等音频到设备，导入文件夹后按歌曲、歌手、专辑和歌单管理，查看歌词、封面，使用耳机长时间听歌；Windows 使用桌面窗口，Android 需要稳定息屏播放和蓝牙耳机控制。

### 0.2 产品硬约束
1. **音频文件属于用户**：只能读取/播放用户指定或系统授权的本地文件；不能擅自修改、转码、移动或删除源文件。
2. **本地元数据权威**：内嵌标签为默认主要信息源；用户手动修正优先级最高；在线信息仅补全、纠错候选和缓存；网络故障不影响基本功能。
3. **无需账号与服务器**：不包含注册登录、云曲库、云盘、推荐算法、社交功能、播放限制、VIP 或广告。
4. **最小资源占用**：优先原生编译、事件驱动、增量处理，不通过 WebView/Electron 承载主要 UI；禁止为看不见的 UI 持续刷新；**界面中不存在无限循环动画**。
5. **跨平台但不强求底层统一**：共享音乐库、业务逻辑和尽可能多的 UI；各平台使用合适的原生播放及媒体生命周期能力。
6. **可靠和可迁移**：文件夹变化、数据库重建、应用升级和设备权限变化时尽量保留歌单及用户修正；具备可读的备份导出格式。
7. **安全与隐私**：除用户显式启用的在线元数据/歌词查询，以及用户主动点击的外部链接外，无主动联网、遥测、广告 SDK 或后台收集行为。

### 0.3 当前范围明确不做
流媒体搜索/下载、绕过 DRM、在线播放、跨设备云同步、第三方音乐账户登录、在线歌单订阅、音乐商店、桌面歌词悬浮窗、专业音频编辑、复杂 DSP、多房间投放、Android 常驻无意义保活、后台全库自动音频指纹识别。

以下列为 **P2 或更远**，当前不实现：WASAPI 独占模式、应用内界面缩放、平板/横屏专用布局、Android Auto / Wear OS、桌面迷你播放器模式、Windows 文件关联（“打开方式”）、繁简互搜。

## 1. 平台、技术路线与架构

### 1.1 首选技术栈

| 层 | 技术选择 | 说明 |
| --- | --- | --- |
| 共享界面 | **Slint** | 声明式原生 UI；需在早期验证 Android 接入、中文/日文字体、输入框、长列表与渲染占用 |
| 共享业务核心 | **Rust** | 音乐库、歌单、队列规则、标签解析、搜索、歌词、数据库迁移和缓存 |
| 本地数据库 | **SQLite**（例如 rusqlite） | 单设备独立数据库，WAL；包含 schema version 和迁移机制 |
| 标签解析 | Rust `lofty` 等 | 验证各格式的标签、嵌入封面/歌词、字符集；只读。扫描阶段不解码封面像素 |
| 字符集修复 | `encoding_rs` + `chardetng`（或经验证的等价方案） | 处理中文 MP3 常见的“GBK/Big5/Shift-JIS 字节被声明为 Latin-1”乱码，见 FR-02 |
| 图片解码/缩放 | `image`（仅开启 jpeg/png 特性）或等价轻量方案 | 只在后台线程生成缩略图 |
| Windows 解码 | Symphonia | **已知（M0 复核）**：Symphonia 0.5 系列支持 MP3/FLAC/AAC-LC/ALAC/Vorbis/PCM，**不含 Opus 解码，不支持 HE-AAC**。Opus 需兼容层（如 libopus 绑定），HE-AAC 需记录为限制或另行处理 |
| Windows 输出 | CPAL（WASAPI 共享模式）或经验证的方案 | 共享模式下设备混音采样率通常固定（如 48 kHz），**必须重采样**（如 `rubato`）；CPAL 不会自动跟随系统默认设备切换，需监听设备变化（`IMMNotificationClient`）并重建输出流 |
| Windows 媒体会话 | SMTC（`souvlaki` 或 `windows` crate 的 `ISystemMediaTransportControlsInterop`） | 系统媒体浮层、媒体键、锁屏信息 |
| Windows 文件监控 | `notify`（ReadDirectoryChangesW） | 事件合并去抖后增量处理 |
| Android 音频 | **Kotlin + AndroidX Media3 ExoPlayer** | 在媒体前台服务中拥有 Player/MediaSession；音频解码与蓝牙传输交给 Android 系统和 Media3 |
| Android 文件访问 | **直接路径访问**（API 30+ `MANAGE_EXTERNAL_STORAGE` / ≤29 `READ_EXTERNAL_STORAGE`） | 个人自用不上架商店；授权后直接访问内部存储公共目录（如 `Music`、`音乐`）及同目录歌词/封面，Rust 侧与 Windows 共用文件扫描逻辑；SAF 留作 P1 备选 |
| 原生桥接 | Rust JNI / Android 平台适配层 | 严格定义播放命令、回调、播放状态、权限状态与目录查询接口 |
| 在线信息（用户启用后，P1） | LRCLIB / MusicBrainz / Cover Art Archive | 可插拔 Provider；本地缓存；限速、超时、断网回退 |
| 图标 | **Lucide**（ISC 许可）SVG，随仓库内置 | 统一线性图标，见 UI 规范 2.6 |

**Slint 是首选而非无条件锁死。** 必须先做 Windows + Android 技术验证（第 7 节 M0）。如 Slint + Android 原生媒体服务的集成不可接受，应记录具体问题、基准测试和替代方案；默认备选为 Qt Quick/C++，不要未经记录就换成 Electron/Tauri。

**项目与 Slint 许可（已确定）：**
- 本项目自身源码采用 **MIT License**。
- Slint 采用 **Slint Royalty-Free License**（桌面与移动端免版税）：按官方条款在“关于”页嵌入官方 `AboutSlint` 组件（如将来在公开网页提供二进制下载，同步保留署名要求）。
- 引入其他第三方依赖时须确认与 MIT / Slint Royalty-Free 兼容（已知候选如 Symphonia MPL-2.0、lofty MIT/Apache-2.0、rusqlite MIT、Lucide ISC、Media3 Apache-2.0、libopus BSD-3-Clause 均兼容），不得引入未评估的强传染性 GPL 依赖。

### 1.2 模块结构（建议）

```text
weiwan/
  crates/
    weiwan-domain/          # Track/Album/Artist/Playlist/Queue 等实体与规则（纯逻辑，无 IO）
    weiwan-library/         # 扫描、索引、元数据解析、字符集修复、分组、增量变更
    weiwan-persistence/     # SQLite、迁移、缓存、备份导入导出
    weiwan-lyrics/          # LRC 解析、嵌入/侧车歌词、Provider 接口
    weiwan-online-metadata/ # 可选联网查询接口、限流、候选打分（P1，P0 只留接口）
    weiwan-playback/        # 跨平台播放命令与事件协议、Windows 解码/输出引擎
    weiwan-windows/         # Windows 文件访问、SMTC、设备监听、托盘
    weiwan-android/         # Rust 侧 Android Bridge / 权限与媒体服务适配
    weiwan-app/             # 应用状态、UI 适配层（Model 实现、命令分发）
  ui/
    shared/                 # theme.slint、基础组件、图标；两端共用
    desktop/                # Windows 布局与页面
    mobile/                 # Android 布局与页面
  apps/
    windows/                # Windows 入口，输出 Weiwan.exe
    android/                # 应用名「未完」，applicationId app.weiwan.player；Gradle/Kotlin Media3 Service/NativeActivity 包装
    ui-gallery/             # 桌面端 UI 截图工具：用夹具数据渲染各页面（见 NFR-04）
  tests/
    fixtures/               # 测试音频、标签样本、UI 夹具数据
  docs/
    architecture.md
    ui-spec.md              # 复制自《UI/UX 规范》，随代码演进维护
    decisions/              # ADR 技术决策记录
    performance.md
    progress.md
    screenshots/            # 每个里程碑的 UI 截图
```

结构可按编译要求调整，但必须保持**UI、业务规则、媒体播放引擎**解耦，禁止将实际播放生命周期绑定到 Android 的 Activity/Slint 页面。

### 1.3 跨平台统一播放接口

至少抽象：`setQueue(items, startIndex, context)`、`applyQueueEdit(edit)`、`play()`、`pause()`、`stop()`、`seek(position)`、`next()`、`previous()`、`skipTo(queueItemId)`、`setRepeatMode(off|all|one)`、`setShuffle(enabled)`、`setVolume(value)`（仅 Windows 生效）、`getState()`、`subscribeEvents()`。

状态必须包含：`Idle / Loading / Playing / Paused / Buffering(如适用) / Ended / Error`，当前 QueueItem ID 与 Track ID、位置、时长、播放队列索引、错误分类。以**音频引擎的实际状态**为准，UI 只是订阅者。跨 JNI/线程的更新不能阻塞实时音频回调。

### 1.4 播放队列与状态的权威归属（v1.2 新增，M0 验证）

- **Rust 核心是进程级单例**：由应用进程（Windows 主进程；Android 由 `Application` 或首个启动的组件——Activity 或 MediaSessionService——触发初始化）创建一次，持有数据库、音乐库索引与逻辑队列。Android 上 Activity 销毁重建、Slint `android_main` 重入时不得重复初始化或丢失状态。
- **逻辑队列权威 = `weiwan-domain::Queue`**：所有队列编辑（播放下一首、添加、移除、排序、随机重排）在 Rust 中计算，并负责持久化。
- **Windows**：Rust 播放引擎直接消费队列。线程模型：解码线程（Symphonia → 重采样 → 环形缓冲）→ 输出回调（只读环形缓冲）；预解码下一首以支持 Gapless；控制命令经通道下发，状态事件经通道上报。
- **Android**：MediaSessionService 中的 ExoPlayer 持有**按播放顺序展开的 MediaItem 列表**（`mediaId = QueueItem.id`，URI 为本地 `file://`；P1 如接入 SAF 则扩展 `content://`）。Rust 编辑队列后向 Service 下发增量操作（`add/move/removeMediaItem`）；ExoPlayer 自身 `shuffleModeEnabled = false`（顺序由 Rust 计算后下发），循环模式直接映射到 ExoPlayer。通知栏/蓝牙/锁屏的命令由 ExoPlayer 原生处理，`onMediaItemTransition` 等事件经 JNI 回报 Rust 以更新当前项与持久化——**UI 不存在时也必须成立**。
- UI 与 Service 之间通过 Kotlin `MediaController` 通信，再经 JNI 暴露给 Rust/Slint；不得让 Slint 直接持有 Player。
- M0 必须测试 10,000 项队列下 ExoPlayer/MediaSession/系统媒体控件的内存与响应；若不可接受，改为**滑动窗口**（当前项前后各 N 项，Rust 按需补充）并写 ADR。

## 2. 功能需求（P0）

### FR-01 本地音乐库导入与扫描

**来源与权限模型**

| 平台 | 文件访问方式 | 权限要求 | 侧车 LRC / `cover.jpg` |
| --- | --- | --- | --- |
| Windows | 选择一个或多个本地文件夹，递归扫描 | 系统文件对话框授权 | 可用 |
| Android（P0，个人自用） | 内部存储公共文件夹直读（如 `/storage/emulated/0/Music`、`/storage/emulated/0/音乐` 或用户任选目录），递归扫描 | API 30+：`MANAGE_EXTERNAL_STORAGE`（引导至系统设置页开启“所有文件访问权限”）；API 26–29：`READ_EXTERNAL_STORAGE`（Android 10 启用 `requestLegacyExternalStorage="true"`） | **可用**（Rust 原生文件系统直接读取） |

- **Android 目录选择与首次导入**：因为明确不上架应用商店、个人自用，P0 采用上述直接路径访问方案，**不在 P0 接入 MediaStore 扫描**（避免混入铃声/语音且读不到侧车文件），也不在 P0 维护复杂的 SAF `DocumentsContract` 批量遍历（SAF 保留为 P1 备选，仅在将来兼容外置 SD 卡或商店分发时启用）。
- 授权完成后，Android 端提供**应用内文件夹选择器**：从主内部存储根目录（`Environment.getExternalStorageDirectory()`，通常为 `/storage/emulated/0`）开始浏览，自动探测并置顶推荐已存在的 `Music` 与 `音乐` 目录，支持多选并加入音乐库；同样支持添加任意其他子目录（含中文目录名、`Download` 子目录等）。
- 若 Android 权限被用户撤销，或目标文件夹被删除/外部存储拔出，扫描与读取须优雅降级：将对应文件夹标记为 `inaccessible`，其下歌曲标为 `missing`，并在顶部显示错误横幅引导重新授权（见 UI 规范 6.7 / 7.7），不得崩溃。
- 不上传文件，扫描时不修改文件。
- 识别常见扩展名及真实容器：**MP3、FLAC、M4A/AAC、WAV、Ogg/Vorbis、Opus** 为目标格式；逐平台列出通过测试的解码器与例外，必要时加入明确的兼容层，严禁把不支持的文件显示为可播放（状态 `unsupported`，UI 显示“不支持”标记）。
- 读取歌名、歌手（含多值）、专辑、专辑歌手、曲号、碟号、发行年份、流派、时长、采样率、位深、比特率、编码、是否合辑、排序标签（`TITLESORT` 等）、是否含内嵌封面/歌词。
- **增量扫描（P0）**：按来源定位、文件大小、修改时间判断新增/变更/缺失；不得每次启动对整库做完整哈希。Windows 运行中用文件监控事件（合并去抖 ≥1 s）；Android 在应用回到前台且距上次扫描 > 10 分钟、或用户手动刷新时检查。
- 文件不可用时标记 `missing`，保留 Track、歌单引用与用户修正；P0 支持**手动重新定位**（为单曲指定新文件）。基于内容指纹的自动移动识别属于 M3。不允许仅靠文件名识别身份。
- 重复文件先显示重复候选（P1 界面），绝不自动删除或合并。
- 扫描不能卡 UI 或音频线程；按批次提交数据库（每 500 首或每 1 秒，先到为准），新歌曲渐进出现在列表中且不重置滚动位置；允许暂停和取消；完成后汇总新增/更新/缺失/失败数量。
- 移除音乐文件夹：二次确认；该文件夹下的歌曲从音乐库视图移除，但**歌单与收藏中的引用保留并显示为“不可用”**，重新添加同一文件夹后自动恢复。

### FR-02 元数据、分组与封面

- 显示优先级：**用户覆盖值 > 文件内嵌标签 > 联网补全值（P1）> 文件名回退**。
- 必须保存原始值、来源、用户覆盖值；在线查询不可静默覆盖原始标签或用户修正。
- 缺字段从文件名推断时只作为候选，不能把猜测写回源文件。
- **字符集修复**：ID3v1、以及声明为 ISO-8859-1 的 ID3v2 文本帧，若其字节按 GBK/GB18030、Big5、Shift-JIS 解码得到高置信度的有效文本，则采用修复结果并记录 `encoding_fixed`；无法确定时保留原值。LRC 文件同理（UTF-8/UTF-16 BOM 优先，其次检测 GB18030）。必须有测试样本。
- **多歌手**：优先使用多值标签（ID3v2.4 空字符分隔、Vorbis 多个 `ARTIST` 字段等）；单值字符串按分隔符 `/`、`;`、`、`、` feat. `、` ft. `、` & ` 拆分，并内置常见例外名单（如 `AC/DC`、`Simon & Garfunkel`、`Earth, Wind & Fire` 等）；P1 可在设置中自定义例外名单。
- **专辑分组键**：`album_key = norm(专辑歌手 ?? 第一歌手) + 分隔符 + norm(专辑名)`；`norm` = NFKC + 大小写折叠 + 去首尾空白 + 合并连续空白。合辑（`TCMP`/`COMPILATION = 1`，或专辑歌手为 `Various Artists` / `群星`）以“群星”作为专辑歌手。无专辑名的歌曲归入一个“未知专辑”项，排在最后。同一 `album_key` 中显示名取出现次数最多的原始写法。
- **歌手列表**：取拆分后的歌曲歌手（不仅是专辑歌手）；歌手详情页展示“专辑”（该歌手为专辑歌手的专辑）与“歌曲”（含该歌手参与的全部歌曲）。
- **排序键**：每个标题/歌手/专辑预计算 `sort_key` 存库：优先使用排序标签；去掉开头空白与标点；大小写折叠。P0 排序规则：数字 → 拉丁字母 → 其他（按码位）；P1 引入拼音排序与字母索引条，届时只需重算 `sort_key`。
- 封面优先级：用户手选 > 内嵌 > 同目录约定文件（`cover/folder/front.jpg|png`，文件夹可访问时）> 已确认在线匹配（P1）> 默认占位。用户可为**专辑**设置封面（作用于该专辑全部歌曲）或为单曲设置。
- 封面按内容哈希去重；缩略图分档：**S = 96 px**（列表、迷你播放器）、**M = 320 px**（网格、专辑页头），以 JPEG 质量 85 存入磁盘缓存（默认上限 128 MB，LRU）；正在播放大图按需从原图解码并缩放到 ≤ 800 px，只在内存保留当前一张。列表中禁止解码原图。
- P0 支持用户在软件内修改歌名、歌手、专辑、专辑歌手、曲号、碟号、年份、流派与封面，可按字段随时重置为文件原值。
- P1 再提供谨慎的“写回音频文件标签”功能：显式操作、备份、失败回滚和格式兼容测试。

### FR-03 音乐库浏览与搜索

- 导航入口（两端一致）：**歌曲、专辑、歌手、文件夹、收藏、最近播放、歌单**。各端位置见第 4 节与 UI 规范。
- 列表排序：歌名、歌手、专辑、时长、添加时间；专辑内按碟号+曲号。排序选择按视图分别记忆。
- **全局搜索**：匹配歌名、歌手、专辑；不区分大小写，经 NFKC 归一（全角/半角统一）；子串匹配，支持单个汉字/假名查询；输入去抖 150 ms；结果分“歌曲 / 专辑 / 歌手”三组。P1 支持拼音全拼/首字母。
- 搜索实现建议：1 万～5 万首规模下，**内存中的归一化字符串子串扫描**即可满足 < 50 ms；不要使用 SQLite FTS5 默认分词器（不切分中日文），trigram 分词又无法匹配 1–2 字查询。
- 大型列表必须虚拟化，禁止一次创建成千上万个 UI 行节点；专辑网格同样必须虚拟化（实现方式见 UI 规范 9.2）。
- 允许打开文件所在位置（Windows）或查看文件信息（Android）。
- **最近播放**：一首歌播放达到 `min(30 秒, 时长的 50%)` 或播放到结尾即记录一次 `PlayEvent`；列表按最后播放时间倒序显示去重后的最近 500 首。

### FR-04 播放与播放队列

**基础控制**：播放/暂停、上一首/下一首、拖动进度、随机（开/关）、循环（关 → 列表循环 → 单曲循环，循环切换）。Windows 另有应用内音量与静音；Android 使用系统媒体音量（硬件音量键），不提供应用内音量滑块。

**队列语义（规范性）**

| 操作 | 行为 |
| --- | --- |
| 在列表中双击（Windows）/ 点按（Android）一首歌 | 用**当前视图的完整列表**（按当前排序）替换队列，从该歌曲开始播放；记录队列来源（如“专辑《叶惠美》”）。随机开启时：该歌曲为第一首，其余随机。 |
| 播放全部 | 替换队列，关闭随机，从第一首开始。 |
| 随机播放 | 替换队列，开启随机，从随机一首开始。 |
| 播放下一首 | 插到当前歌曲之后、**已插播项之后**（多次“播放下一首”按添加先后播放）。不受随机影响。 |
| 添加到队列 | 追加到队列末尾。 |
| 开启随机 | 当前歌曲保持不动，其后项随机重排；保存原始顺序。 |
| 关闭随机 | 恢复原始顺序，播放位置停留在当前歌曲。 |
| 上一首 | 当前播放位置 > 3 秒时回到本曲开头；否则播放上一项（与 ExoPlayer 默认行为一致）。 |
| 到达队列末尾 | 循环关闭：停止，保留最后一首并定位到 0:00，状态 `Ended`；列表循环：回到第一项；单曲循环：重复当前曲（“下一首”按钮仍切到下一项）。 |
| 跳到队列中某项 | 直接播放该项；中间项不删除。 |
| 清空队列 | 清除“接下来”的全部项，保留当前歌曲。 |
| 队列为空 | 播放控件禁用；Windows 播放栏显示“未在播放”；Android 隐藏迷你播放器。 |

- **播放队列独立于歌单**：编辑队列不影响歌单；同一首歌可在队列中出现多次（以 QueueItem ID 区分）。
- **持久化时机**：切歌、暂停、队列编辑（去抖 1 秒）、播放中每 10 秒、应用转入后台/退出时。应用重启后恢复队列与位置，**恢复为暂停状态**，不自动出声。
- **自动切歌与容错**：前一首结束自动播下一首；遇到文件缺失或解码失败时自动跳过并以轻提示告知（连续失败 5 首则暂停并提示），不得崩溃。
- **Gapless**：P0 预留接口与测试；对可可靠实现的格式启用（MP3 需依赖 LAME/Xing 头中的编码器延迟与填充信息）。逐格式记录支持情况。
- 音频输出不由 UI 刷新驱动，禁止在实时音频回调内做磁盘访问、数据库事务、网络请求或内存分配。
- Windows 音量使用感知曲线（例如滑块值 `v ∈ [0,1]` 映射为增益 `v³`，或 −60 dB～0 dB 对数映射），默认 100%，持久化。

### FR-05 歌单、收藏与数据迁移

- 新建/重命名/删除歌单；向歌单增删曲目、手动排序；收藏/取消收藏。
- 向歌单添加已存在的歌曲时默认跳过并提示“已在歌单中”；批量添加时只添加不存在的部分，并告知数量。
- “收藏”不是普通歌单：按收藏时间倒序展示，不可手动排序、不可删除。
- Track 使用持久 UUID；歌单引用 Track ID，而非仅靠绝对路径。
- 支持导入/导出 M3U8（适合具备可访问路径的场景）和应用自有 JSON（保留歌单、收藏、修正值及尽可能多的重定位线索）。
- 导出备份不包含用户的音频二进制；导入先做预览和冲突处理，不能无提示覆盖现有数据库。
- SQLite 数据库使用版本迁移；迁移前自动备份旧库，迁移失败时保留备份并提示恢复。

### FR-06 歌词

- 解析能力：普通文本歌词；LRC 逐行时间戳 `[mm:ss.xx]`/`[mm:ss.xxx]`；**一行多个时间戳**（`[00:12.00][01:30.00]副歌`，展开为多行）；`[offset:±ms]`；**同一时间戳的多行视为“原文 + 翻译”**（第一行为主，其余为译文）；元信息标签（`ti/ar/al/by`）忽略显示；增强型逐字时间 `<mm:ss.xx>` P0 解析时剥离，不做逐字高亮。
- 查找顺序：**用户指定的歌词 > 同目录同名 LRC（文件夹可访问时）> 音频内嵌歌词（ID3 `USLT`/`SYLT`、Vorbis `LYRICS`/`UNSYNCEDLYRICS`、MP4 `©lyr`）> 本地已确认缓存 > 联网搜索候选（P1）**。
- P0 提供“导入歌词文件…”（Windows 文件选择器；Android 系统文件选择器或目录选择，内容复制进应用数据），即“用户指定的歌词”。
- 同步歌词随播放进度高亮，点击某行跳转到该时间；普通歌词可滚动浏览。行切换由“到下一时间戳”的单次定时器驱动，seek/暂停时重算，**不得逐帧轮询**。
- 每首歌可保存用户歌词偏移（±0.5 秒步进），与文件内 `offset` 叠加。
- 联网歌词只在用户明确允许时查询；允许禁用 Provider、手动选候选、取消匹配、清空缓存（P1）。
- 下载歌词写入应用缓存；P1 才允许主动导出为音频旁的 `.lrc` 文件。

### FR-07 桌面系统集成（Windows）

- **关闭按钮行为**可设置：`隐藏到托盘并继续播放`（默认）/ `退出`。
  - 当设为“隐藏到托盘并继续播放”时显示系统托盘图标；双击托盘图标显示并激活主窗口；右键托盘菜单：播放/暂停、上一首、下一首、显示主窗口、退出。
  - 当用户改选“退出”时不显示托盘图标（不强制常驻托盘）。最小化按钮始终为普通最小化。
- **单实例**：再次启动 `Weiwan.exe` 时激活已有窗口（若已隐藏在托盘，同样恢复并激活）。
- 窗口标题：播放中为 `歌名 - 歌手 · 未完`，否则为 `未完`（便于任务栏识别）。
- 记忆窗口大小、位置、最大化状态；恢复时若位置不在任何显示器内则居中。最小窗口 860×560，默认 1200×760（逻辑像素）。
- 支持系统媒体快捷键、耳机多媒体按钮，接入 SMTC，显示标题、歌手和封面。
- 默认跟随系统输出设备；设备断开时暂停（避免意外外放），默认设备切换时迁移到新设备并保持原播放/暂停状态。
- 正确处理休眠/唤醒（唤醒后保持暂停）、文件被占用、输出设备初始化失败等情形。
- 数据目录：默认 `%LOCALAPPDATA%\Weiwan\`；若 `Weiwan.exe` 同目录存在 `weiwan.portable` 文件，则使用同目录 `data\`（便携模式）。
- P1：任务栏缩略图按钮（上一首/播放/下一首）、拖放文件夹到窗口以添加音乐文件夹；P2：文件关联（“打开方式”）。

### FR-08 Android 息屏与后台播放

- **必须使用 AndroidX Media3 ExoPlayer + MediaSessionService 或 MediaLibraryService**；Player 与 MediaSession 在 Service 中，不由 Activity 生命周期持有。
- 声明 `FOREGROUND_SERVICE` 与 `FOREGROUND_SERVICE_MEDIA_PLAYBACK`（API 34+）、服务类型 `mediaPlayback`。媒体会话通知豁免 Android 13 的通知权限要求，P0 不主动申请 `POST_NOTIFICATIONS`（M0 实测确认）。
- 熄屏、切换其他 App、从最近任务列表划掉界面时：按 Media3 官方推荐生命周期，正在播放则继续；未在播放则停止服务并释放资源。
- 处理音频焦点（来电、导航、其他 App 请求）、蓝牙断开/有线耳机拔出（`ACTION_AUDIO_BECOMING_NOISY` → 暂停）、播放异常、音频输出设备变化。
- 支持用户在通知栏、锁屏、蓝牙耳机暂停、播放、上下首，状态和封面正确同步——**界面进程不在前台、Activity 已销毁时同样有效**（见 1.4）。
- 息屏或 Activity 不可见时 Slint UI 不轮询、不重绘；Rust 停止向 UI 推送进度；回到前台时一次性同步状态。
- 系统返回键/返回手势：按 UI 规范 4.3 的返回栈逐层关闭；回到根页面后再次返回则退到后台（不结束播放）。
- **P0 锁定竖屏**（`android:screenOrientation="portrait"`）；横屏与平板布局为 P2。
- P1：Media3 播放恢复（`onPlaybackResumption`，系统媒体控件/蓝牙在应用未运行时恢复播放）、Audio Offload（并验证与 Gapless、音量处理的兼容）。
- 不使用无意义的后台心跳、定时唤醒、无障碍权限或“永久保活”技巧；被用户强行停止、权限撤销、系统回收后的恢复按官方机制处理。

### FR-09 设置与故障反馈

- P0 设置项（完整结构见 UI 规范 5.12 / 6.9）：音乐文件夹（添加/移除/重新扫描/排除）、Android 文件访问权限状态与去设置入口、启动时检查变化、关闭窗口行为（Windows，默认隐藏到托盘并继续播放）、启动时恢复上次队列、主题（浅色/深色/跟随系统，默认跟随系统）、减少动态效果、封面缓存上限与清理、备份导出/导入、诊断日志导出/清理、关于（版本、MIT 许可证与第三方开源许可、官方 `AboutSlint` 组件）。
- **未实现的功能不显示任何占位入口**（不出现“即将推出”的按钮或灰色开关）。在线服务设置在 P1 实现时再出现。
- 界面缩放：P0 跟随系统 DPI（Windows 显示缩放、Android 屏幕密度）；Android 系统字体大小的支持情况在 M0 验证；应用内缩放为 P2。
- 错误要面向用户：文件不存在、权限不足、格式不支持、解码失败、输出设备断开、网络超时、歌词无结果等分别提示，并提供重试、重新定位或重新授权操作（文案见 UI 规范 8.3）。**不得向用户展示原始错误字符串或调试输出**。
- 日志默认保存在本机且可清理（滚动文件，总量上限 10 MB）；不记录不必要的个人信息，不上传；可导出诊断日志。

### FR-10 界面语言与本地化（v1.2 新增）

- 所有用户可见文案使用 Slint `@tr()` 并配合 gettext 工具链，禁止在逻辑代码中拼接中文句子。
- **P0 仅提供简体中文**，保留完整 `@tr()` 翻译接口；英文界面为 P1 按需补充。
- 数字、时长、日期格式统一由一个格式化模块提供（规则见 UI 规范 8.4）。

## 3. 在线元数据与歌词 Provider（P1，接口在 P0 预留）

- LRCLIB：查询普通/同步歌词；使用有标识的 User-Agent，遵守 `429` 和 `Retry-After`；候选按歌名、歌手、专辑、时长评分；不可仅凭同名就自动强制匹配。
- MusicBrainz：补充录音版本、发行与专辑信息；请求速率**不超过每秒 1 次**，设置可识别 User-Agent。
- Cover Art Archive：根据确认的 MusicBrainz release MBID 请求封面；缓存缩略图，避免重复下载。
- Provider 统一实现 `search() / getDetail() / getLyrics() / getArtwork()` 的能力子集，单个 Provider 故障不能阻塞本地播放。
- 对中文/日文歌曲允许查看多个候选并手动匹配；记录来源、匹配时间和用户确认状态。
- 不做“打开软件就为全部曲目自动发起上万次请求”；批量补全必须显式触发、可取消、有限流。
- 首次启用任何在线功能时，用一次性说明告知将发送的信息（歌名、歌手、专辑、时长）与目标服务。
- **版权与服务条款**：API 可访问不代表歌词文本可任意再分发；只做私人本地缓存，发布前复核各 Provider 条款和授权。

## 4. UI / UX 摘要（规范全文见《UI/UX 规范 v1.2》）

- **风格**：Sage Paper——暖纸色、低饱和鼠尾草绿、深墨绿文字、大量留白；以字号/字重/颜色/细线建立层级，少卡片、少阴影、少圆角、无渐变、无模糊、无无限动画。提供深色主题 Sage Ink。
- **Windows**：左侧导航（顶部含搜索框；歌曲/专辑/歌手/文件夹；收藏/最近播放；歌单列表）+ 中间内容区 + 底部固定播放栏（80 px）。“正在播放/歌词”覆盖内容区；播放队列为右侧抽屉。窗口宽度 < 1000 px 时导航收为图标栏。
- **Android**：底部导航 3 项（音乐库 / 搜索 / 歌单）；音乐库内用顶部文字标签切换歌曲/专辑/歌手/文件夹；收藏与最近播放置于“歌单”页顶部；迷你播放器固定在底部导航之上；全屏播放页可在封面与歌词之间切换，队列为底部弹层。
- **给实现 Agent 的硬规则**：所有颜色/字号/间距/圆角/时长来自 `ui/shared/theme.slint`；不使用 Slint std-widgets 的默认外观控件（仅允许 `ListView`/`ScrollView` 承担虚拟化与滚动，以及仅限“关于”页使用的官方 `AboutSlint` 署名组件）；每个里程碑提交 UI Gallery 截图并通过 UI Lint（UI 规范第 11 节）。

## 5. 非功能需求：资源、稳定性与测试

### NFR-01 性能规则
- 使用 Release 构建评估，明确 OS、设备型号、音频格式、曲库数量、统计时间、监控工具；不要比较 Debug 数据。
- 首次目标以**10,000 首歌曲**、不少于 1,000 张专辑、混合中文/英文/日文曲库进行列表与搜索压力测试。
- 不在 UI 线程解析整首音乐、计算哈希、遍历全盘、解码图片或进行数据库长事务。
- 所有列表与网格虚拟化；封面缩略图缓存有大小上限（默认 128 MB 磁盘缓存、可配置）；内存中解码后的缩略图 LRU 上限约 32 MB；大图像异步解码。
- 播放进度 UI 可见时以约 4 Hz 更新进度条、1 Hz 更新时间文本；窗口最小化/隐藏、Android 后台/息屏时停止推送与重绘。
- 播放状态变化不得导致列表 Model 整体重建：“当前播放行”通过绑定比较 `row.track-id == Player.current-track-id` 实现。
- 不常驻扫描进程；文件监控支持时采用 OS 事件，缺失时在用户打开应用/手动刷新时增量扫描。

### NFR-02 暂定性能目标（M0 实测后冻结）
- Windows：10k 曲库已索引情况下，搜索/筛选/排序目标交互反馈 < 300 ms（p95，参考测试机）；列表滚动目标 60 fps，无明显掉帧；**静置 CPU 平均 < 1%**（无扫描、无播放、窗口可见）。
- Windows：冷启动到可交互（10k 曲库）目标 < 1.5 s；空闲常驻内存目标 ≤ 120 MB；播放时目标 ≤ 180 MB（参考测试机与渲染器，软目标，不能牺牲稳定性或 Unicode 正确性）。
- Windows：本地 SSD 首次扫描 10k 首（仅标签）目标 ≤ 2 分钟，期间 UI 可操作、可播放。
- Android：冷启动到可交互目标 < 2 s（中端参考机）；正在息屏播放时，不进行 UI 帧渲染或周期性库扫描；记录 PSS/CPU/电池消耗并与最小 Media3 样例对照；不事先编造统一 PSS 上限。
- Windows/Android：产品稳定性目标为可连续播放 2 小时，无崩溃、音频线程阻塞或持续增长的内存泄漏，切歌异常后可恢复。开发验收用短样本检查进度、进程存活、内存采样和异常恢复。单项验收含准备、等待和结果回读，最多 180 秒，到时结束并报告实际结果。禁止小时级长测，也不得拆成连续短测累加时长。
- 若上述目标实测不达标，必须提供性能报告、热点分析和降级/优化方案，不能只称“框架比较轻量”。

### NFR-03 格式与系统测试矩阵
- 音频：MP3 CBR/VBR（含 LAME gapless 头）、FLAC、AAC-LC in M4A、HE-AAC（记录结果）、ALAC、WAV、Ogg Vorbis、Opus；含中文/日文/emoji 文件名，缺标签、错标签、**GBK 乱码标签**、嵌入封面、多值歌手，损坏文件、零字节文件、超大封面（> 5 MB）。
- 音频行为：暂停、快进、随机、连续切歌、文件突然移除、设备切换、采样率变化（44.1k/48k/96k 混播）、编码格式混合播放。
- Windows：无蓝牙/蓝牙 SBC、AAC（系统支持时）、USB DAC 或有线声卡；默认设备切换；休眠/唤醒，关闭窗口退出/托盘继续播放。
- Android：锁屏播放默认观察 1 分钟，唤醒后回读实际进度。按涉及的功能验证切换应用、通知栏操作、耳机按钮、蓝牙断开、来电/导航音频焦点、所有文件访问权限撤销与恢复、中文目录扫描与播放、近期任务划除和 Activity 回收后从通知栏返回。日常使用 Android 14 或 16 的一台模拟器，实体耳机和系统后台行为在用户的 Android 17 手机上补验。
- 正式测试标记操作系统强制停止/厂商系统极端限制的行为与恢复方式；不要以“永久保活”作为需求。

### NFR-04 UI 质量与可验证性（v1.2 新增）
- 提供 `apps/ui-gallery`：使用夹具数据（`tests/fixtures/ui/`，非真实音乐库）在桌面上渲染所有页面与状态，并输出 PNG 截图（桌面布局与手机布局都在桌面渲染）。规格见 UI 规范第 11 节。
- 夹具数据只能用于 Gallery 与测试，不得作为产品功能的假数据。
- 提供 UI Lint 脚本（CI 执行），检查硬编码颜色/字号、禁用控件、阴影位置与未翻译文案。

## 6. 数据模型与一致性约束

至少包含以下实体（字段可扩展，必须写迁移）：

```text
LibraryRoot(id: UUID, kind: windows_dir | android_dir, locator, display_name,
            enabled, status: ok | inaccessible, last_scan_at)   # P1 预留 saf_tree
ExcludedFolder(root_id?, locator)
Track(
  id: UUID,
  root_id?: UUID,
  source_kind: windows_path | android_path,                      # P1 预留 android_saf
  source_locator: String,            # 文件系统路径（P1 预留 content:// URI）
  source_stable_key?: String,        # 平台稳定标识（预留）
  folder_key: String,                # 文件夹视图用的父目录标识
  file_size?: u64, modified_at?: Timestamp, fingerprint?: String,
  duration_ms?: u64, codec?: String, sample_rate?: u32, bit_depth?: u8, bitrate_kbps?: u32,
  has_embedded_cover: bool, has_embedded_lyrics: bool,
  status: available | missing | unsupported | error,
  created_at, last_seen_at
)
TrackTagOriginal(track_id, title?, artists[], album?, album_artists[], disc?, track_no?,
                 year?, genre?, compilation?, title_sort?, artist_sort?, album_sort?,
                 encoding_fixed: bool, ...)
TrackOverride(track_id, field_name, value, changed_at)
AlbumOverride(album_key, field_name, value, changed_at)      # 例如专辑封面
TrackArtist(track_id, artist_key, role: artist | album_artist, position)
Album(album_key, display_title, display_artist, year?, track_count, total_ms,
      artwork_id?, title_sort_key, artist_sort_key)          # 由扫描结果派生，可重建
Artist(artist_key, display_name, sort_key)                   # 派生，可重建
Artwork(id, content_hash, source: user | embedded | folder_file | online,
        original_ref, width?, height?, thumb_s_key?, thumb_m_key?)
TrackArtwork(track_id, artwork_id)
Lyrics(track_id, source: user_file | sidecar | embedded | cache | online,
       kind: plain | lrc, content_ref, user_confirmed, user_offset_ms)
OnlineMatch(track_id, provider, provider_id, confidence, user_confirmed, fetched_at)   # P1
Playlist(id: UUID, name, sort_index, created_at, updated_at)
PlaylistItem(id, playlist_id, track_id, position)
Favorite(track_id, created_at)
QueueItem(id: UUID, track_id, original_index, play_index, inserted_by_user: bool)
PlaybackSnapshot(current_queue_item_id?, position_ms, repeat_mode: off | all | one,
                 shuffle: bool, shuffle_seed?, context_kind?, context_id?, context_title?,
                 volume?, muted?, saved_at)
PlayEvent(id, track_id, played_at, played_ms, completed: bool)
Setting(key, value_json)
SchemaVersion(version)
```

实现约束：
- `Track.id` 不随文件更名或所在目录变化而改变；`source_locator` 是定位信息，不是业务主键。
- 物理重复文件可以拥有不同 Track ID；未来提供可控合并，而非静默合并。
- P0 Android 采用直接路径访问（拥有存储权限后 Rust 原生读取），但保持 `source_kind` 抽象，便于 P1 扩展 `content://`（SAF）而不破坏数据结构；一旦引入 `content://`，不可当作普通路径直接 `open()`。
- 引用缺失的 Track 仍保留，直到用户主动移除或确认清理。
- `Album`/`Artist` 为派生数据，任何时候都可以从 Track + 标签 + 覆盖值重建；用户数据（覆盖值、歌单、收藏、播放记录）不得存放在派生表中。
- 数据库 schema version 随发行版本迁移；迁移失败不能损坏唯一的库文件。

## 7. Agent 开发计划与阶段验收

### M0：技术可行性验证（**先做，严格门禁**）
交付：
1. Windows Slint Release 示例：1,000–10,000 个虚拟化歌曲行、虚拟化专辑网格、CJK 字体回退、缩略图异步加载、搜索、播放栏；用 `theme.slint` 实现 3 个基础组件（按钮、搜索框、滑块）验证视觉还原度；收集内存、CPU、GPU 占用，比较至少两种渲染器（如 femtovg 与 software/skia）。
2. Windows 音频：Symphonia + CPAL + 重采样，44.1k/48k/96k 混播；默认设备切换；确认 Opus、HE-AAC 的实际支持与兼容层方案。
3. Android Slint + Kotlin + Media3 最小闭环：在选定的自用验收环境中验证 FR-01 的文件访问授权。直接扫描并播放 `/storage/emulated/0/Music` 或 `/storage/emulated/0/音乐` 下的音频及同目录 `.lrc` / `cover.jpg`。验证短时锁屏播放、通知栏切歌、耳机按键、切换应用和返回 UI 状态同步。**Activity 销毁后通知栏控制仍有效、重新打开 UI 状态正确**。
4. Android Slint 专项：系统返回键/返回手势能否被捕获、中文输入法输入搜索词、状态栏/手势导航安全区、系统字体大小设置的影响、深浅色切换。
5. Android 10,000 项队列下 MediaSession 表现，决定全量镜像还是滑动窗口。
6. Android Gradle + Rust/JNI 打包链路验证；优先使用 arm64-v8a；记录 APK 体积。
7. ADR：框架、渲染器、Android Activity/Service 集成、队列归属、构建依赖、许可兼容性清单（MIT + Slint Royalty-Free）、初步性能基线与风险。

**M0 不通过时禁止大规模开发 UI。** 记录具体失败和备选方案；禁止用没有测量的“应该很轻量”直接过门禁。

### M1：Windows 可用 MVP
实现：库扫描（含字符集修复、分组）、标签读取、歌曲/专辑/歌手/文件夹浏览、搜索、播放/暂停/切歌、队列（完整语义）、随机循环、收藏歌单、LRC 与内嵌歌词、元数据修正、持久化、错误处理、SMTC、系统托盘（默认关闭隐藏到托盘）、Sage Paper 与 Sage Ink 主题、UI Gallery 与 UI Lint。交付可运行的 Release 程序（优先便携版）、最少 1,000 曲测试结果、截图及运行说明。

### M2：Android 可用 MVP
复用共享业务和 UI 组件，接入文件访问权限与内置文件夹选择器、Media3 前台服务、锁屏通知及耳机控制；完成权限失效恢复、息屏播放、Android 生命周期测试；竖屏手机布局全部页面；交付可安装的 APK、截图与设备测试表。

### M3：可靠性与精细体验
基于指纹的文件移动自动重定位、重复文件候选界面、导入导出完善、歌词/元信息在线 Provider、歌词匹配确认、在线缓存/限流、性能基准和泄漏排查；继续改进 Gapless；Windows 拖放文件夹添加；Android SAF 备选支持与英文界面（按需）。

### M4：按收益排序的可选优化
ReplayGain（优先支持内嵌 RG 标签及专辑模式）、Audio Offload、拼音索引与字母索引条、Android 多选模式、可控标签写回、音频指纹识别、Crossfade、均衡器、智能歌单等。不得拖慢 M0–M2 完成。

## 8. P0 验收清单（Definition of Done）

- [ ] Windows 可以导入文件夹，离线播放实际音频；默认关闭窗口隐藏到托盘继续播放且托盘菜单可控制与退出，改选退出则关闭直接退出；重启后音乐库、歌单与队列仍在（恢复为暂停）。
- [ ] UI 通过 UI 规范第 11 节的截图验收与 UI Lint；浅色（Sage Paper）/ 深色（Sage Ink）主题均无对比度不达标的文字；“关于”页嵌入官方 `AboutSlint` 署名且包含 MIT 许可说明。
- [ ] 产品显示名为「未完」，英文标识为 Weiwan；仓库名为 `weiwan`，Windows 产物为 `Weiwan.exe`，Android `applicationId` 为 `app.weiwan.player`，Sage Paper/Sage Ink 仅用于主题。
- [ ] 至少 MP3、FLAC、AAC/M4A、WAV 可在目标平台实测播放；其余目标格式有明确支持/不支持测试结果与实现计划。
- [ ] GBK 乱码标签样本能正确显示；多值歌手按规则与例外名单正确拆分；专辑分组符合 FR-02。
- [ ] 用户手动修正的元数据不会被重新扫描或在线补全覆盖；软件不会未经确认写回源文件。
- [ ] 队列语义逐条符合 FR-04 表格（有单元测试覆盖）；歌单与播放队列可分别编辑；缺失文件不导致歌单丢失或崩溃。
- [ ] 本地 LRC（含多时间戳、翻译行、offset）和嵌入歌词能正确解析与同步；无网络可以使用本地数据。
- [ ] Android 可授予文件访问权限并选择内部存储中的公共文件夹（如 `Music` / `音乐`），正常读取同目录歌词与封面；息屏、切换应用、Activity 销毁后持续播放，并可通过通知栏及耳机按键操作；锁定竖屏。
- [ ] Android 正确处理耳机拔出、音频焦点、返回键、权限撤销降级与媒体服务释放；停止播放后不无意义保活。
- [ ] 对 10k 曲库测试内存、CPU、搜索响应和滚动性能，附数据、测试方法和未达标原因。
- [ ] 提供 Windows 构建说明、Android 构建说明、源代码、自动化测试和明确的已知问题列表。

## 9. Agent 执行指令

1. **先阅读本规格与《UI/UX 规范》，确认命名约定并实现 M0。** 以 `weiwan/` 作为仓库根目录，应用名为「未完 / Weiwan」，`weiwan` 是仓库名称；不再询问命名或第 11 节已确定的产品决策。不要一口气生成完整应用而忽略 Android 服务验证、许可证或真实性能。
2. 开始前输出简短的模块架构图（文本即可）、计划、关键技术风险和选择理由；然后直接实施可执行代码。
3. 每个里程碑结束时更新 `docs/progress.md`：已完成、构建/测试命令、测量结果、已知限制、下一步；并把 UI Gallery 截图放入 `docs/screenshots/<里程碑>/`。
4. 遇到接口/库版本不确定时查询**官方文档或源码**，记录已验证版本；不能编造支持情况，不能用空函数或假数据伪装完成功能。
5. 编写基本单元测试（LRC 解析、字段优先级、字符集修复、分组与排序键、多歌手拆分与例外名单、队列语义表的每一行、缺失文件与重定位、数据库迁移），对扫描和播放器提供集成测试。
6. **UI 实现必须遵守 UI 规范**：先实现 `theme.slint` 与基础组件，并在 UI Gallery 中逐一截图自查，再拼页面；不得自行发明配色、字号、图标风格或交互模式。规范未覆盖的情况，选择与规范中最相近组件一致的做法，并记入 `docs/ui-spec.md` 的“补充决策”小节。
7. 优先最少依赖和清晰模块边界。引入大型图形、多媒体或网络依赖时，记录增加的构建体积、内存代价、许可证兼容性及必要性。
8. 对破坏性操作（修改源文件、清库、覆盖备份、删除歌单、移除音乐文件夹）必须二次确认；其余合理实现细节可自行决定并写 ADR。
9. 如果当前执行环境缺少 Android SDK/NDK 或设备，可以先完成可编译的代码和自动化测试，明确列出未在真机验证的场景，**不得声称通过真实设备测试**。

## 10. 官方技术资料（实现时应复核当前版本）

- Slint Android：https://docs.slint.dev/latest/docs/slint/guide/platforms/mobile/android/
- Slint 渲染器：https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/
- Slint 翻译（`@tr`）：https://docs.slint.dev/latest/docs/slint/guide/development/translations/
- Slint 授权：https://slint.dev/pricing/
- Android 所有文件访问权限（`MANAGE_EXTERNAL_STORAGE`）：https://developer.android.com/training/data-storage/manage-all-files
- Android Media3 后台播放：https://developer.android.com/media/media3/session/background-playback
- Android Media3 播放恢复：https://developer.android.com/media/media3/session/background-playback#resumption
- Android 前台服务类型：https://developer.android.com/develop/background-work/services/fgs/service-types
- Media3 ExoPlayer：https://developer.android.com/media/media3/exoplayer
- Android SAF 目录访问限制（P1 备选参考）：https://developer.android.com/training/data-storage/shared/documents-files#document-tree-access-restrictions
- Symphonia：https://docs.rs/symphonia/latest/symphonia/
- LRCLIB API：https://lrclib.net/docs
- MusicBrainz API：https://musicbrainz.org/doc/MusicBrainz_API
- MusicBrainz 限流：https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting
- Lucide 图标：https://lucide.dev/
- WCAG 2.2 对比度：https://www.w3.org/TR/WCAG22/#contrast-minimum

## 11. 已确认的产品决策（定稿）

以下事项已由产品负责人确认并同步写入正文，实现 Agent 直接按此执行：

| # | 议题 | 最终决策 |
| --- | --- | --- |
| Q1 | Android 音乐来源与权限 | 个人自用、不上架应用商店；P0 采用所有文件访问权限（API 30+ `MANAGE_EXTERNAL_STORAGE` / ≤29 `READ_EXTERNAL_STORAGE`）+ 本地目录路径直读，支持直接扫描内部存储 `Music`、`音乐` 等公共目录及同目录歌词/封面；P0 不接 MediaStore，SAF 留作 P1 备选 |
| Q2 | 深色主题（Sage Ink） | 进入 P0，默认跟随系统（可切换浅色/深色/跟随系统） |
| Q3 | 界面语言 | P0 仅简体中文，全部文案统一走 `@tr()` 保留国际化接口；英文界面 P1 按需补充 |
| Q4 | Windows 关闭按钮默认行为 | 默认“隐藏到托盘并继续播放”（启用时显示托盘图标）；设置中可改选“退出” |
| Q5 | Windows 拖放与文件关联 | 拖放文件夹添加到音乐库为 P1；文件关联（“打开方式”）为 P2 |
| Q6 | 开源许可证与 Slint 授权 | 项目源码采用 **MIT License**；Slint 采用 **Slint Royalty-Free License**，在“关于”页嵌入官方 `AboutSlint` 组件满足署名要求 |
| Q7 | 多歌手拆分规则 | 多值标签优先 + 分隔符 `/ ; 、 feat. ft. &` + 内置常见例外名单（如 `AC/DC`），P1 支持设置内自定义 |
| Q8 | Android 屏幕方向 | P0 锁定竖屏；横屏与平板布局为 P2 |

---

**最终产品判断标准：未完（Weiwan）即使断网、服务商停摆或数年后重新安装，用户仍然能方便地播放与管理自己的音乐文件；而在 Android 息屏时，它表现得像一个尽量安静、省电的音频服务，不像一个一直运行的图形应用。**
