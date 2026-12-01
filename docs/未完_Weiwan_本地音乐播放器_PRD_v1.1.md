# 未完（Weiwan）｜轻量级本地音乐播放器需求与实施规格

> 文档版本：v1.1 · 2026-12-01  
> 目标平台：Windows 10/11（x64）与 Android（优先 arm64，Android 8.0/API 26 及以上；最终范围依技术验证确定）  
> 文档用途：交给编码 Agent 作为需求、架构约束、开发计划和验收依据。  
> 优先级：P0 必须完成；P1 下一阶段；P2 后续可选。  
> 产品名与仓库名已确定：未完（Weiwan）/ `weiwan`；Sage Paper 仅为 UI 主题名。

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
| 默认 UI 主题 | **Sage Paper** | 暖纸白与低饱和鼠尾草绿主题，不再作为产品名 |

**命名执行规则：** Agent 不要重新征集或自动生成产品名、仓库名、应用显示名。仓库中的 README、元数据、编译产物、测试标题、Android manifest/Gradle 配置、Windows 标题栏与构建脚本都必须使用上述约定。文中旧称 **Sage Paper** 一律仅表示界面主题，不能用作产品名称、仓库名称或主程序名称。不要为了命名新增远程仓库或发布应用；是否推送/发布由用户单独授权。

## 0. 产品定义与不可违背的原则

### 0.1 目标
开发一款**纯本地、离线优先、低资源占用、跨 Windows 与 Android 的个人音乐播放器**。它具备现代音乐软件的易用性，同时不依赖任何音乐平台账户、会员、广告或云端曲库决定本地文件能否播放。

主要用户场景：用户自行保存 MP3/FLAC 等音频到设备，导入文件夹后按歌曲、歌手、专辑和歌单管理，查看歌词、封面，使用耳机长时间听歌；Windows 使用桌面窗口，Android 需要稳定息屏播放和蓝牙耳机控制。

### 0.2 产品硬约束
1. **音频文件属于用户**：只能读取/播放用户指定或系统授权的本地文件；不能擅自修改、转码、移动或删除源文件。
2. **本地元数据权威**：内嵌标签为默认主要信息源；用户手动修正优先级最高；在线信息仅补全、纠错候选和缓存；网络故障不影响基本功能。
3. **无需账号与服务器**：不包含注册登录、云曲库、云盘、推荐算法、社交功能、播放限制、VIP 或广告。
4. **最小资源占用**：优先原生编译、事件驱动、增量处理，不通过 WebView/Electron 承载主要 UI；禁止为看不见的 UI 持续刷新。
5. **跨平台但不强求底层统一**：共享音乐库、业务逻辑和尽可能多的 UI；各平台使用合适的原生播放及媒体生命周期能力。
6. **可靠和可迁移**：文件夹变化、数据库重建、应用升级和设备权限变化时尽量保留歌单及用户修正；具备可读的备份导出格式。
7. **安全与隐私**：除用户显式启用的在线元数据/歌词查询外，无主动联网、遥测、广告 SDK 或后台收集行为。

### 0.3 当前范围明确不做
流媒体搜索/下载、绕过 DRM、在线播放、跨设备云同步、第三方音乐账户登录、在线歌单订阅、音乐商店、桌面歌词悬浮窗、专业音频编辑、复杂 DSP、多房间投放、Android 常驻无意义保活、后台全库自动音频指纹识别。

## 1. 平台、技术路线与架构

### 1.1 首选技术栈

| 层 | 技术选择 | 说明 |
| --- | --- | --- |
| 共享界面 | **Slint** | 声明式原生 UI；需在早期验证 Android 接入、中文/日文字体、输入框、长列表与渲染占用 |
| 共享业务核心 | **Rust** | 音乐库、歌单、队列规则、标签解析、搜索、歌词、数据库迁移和缓存 |
| 本地数据库 | **SQLite**（例如 rusqlite） | 单设备独立数据库，必要时 WAL；包含 schema version 和迁移机制 |
| 标签解析 | Rust `lofty` 等 | 验证各格式的标签、嵌入封面/歌词、字符集；优先只读 |
| Windows 音频 | Symphonia + 原生音频输出抽象（CPAL/WASAPI 或经验证的方案） | P0 验证 MP3/FLAC/AAC/WAV/Ogg 等；不将某个库未经确认的格式支持视为事实 |
| Android 音频 | **Kotlin + AndroidX Media3 ExoPlayer** | 在媒体前台服务中拥有 Player/MediaSession；音频解码与蓝牙传输交给 Android 系统和 Media3 |
| Android 文件访问 | **MediaStore + Storage Access Framework（SAF）** | 通过 `content://` URI、`ContentResolver`、持久授权实现，不依赖裸路径 |
| 原生桥接 | Rust JNI / Android 平台适配层 | 严格定义播放命令、回调、播放状态和文件访问接口 |
| 在线信息（用户启用后） | LRCLIB / MusicBrainz / Cover Art Archive | 可插拔 Provider；本地缓存；限速、超时、断网回退 |

**Slint 是首选而非无条件锁死。** 必须先做 Windows + Android 技术验证（第 7 节 M0）。如 Slint + Android 原生媒体服务的集成不可接受，应记录具体问题、基准测试和替代方案；默认备选为 Qt Quick/C++，不要未经记录就换成 Electron/Tauri。

### 1.2 模块结构（建议）

```text
weiwan/
  crates/
    weiwan-domain/         # Track/Album/Artist/Playlist/Queue 等实体与规则
    weiwan-library/        # 扫描、索引、元数据解析、ID 关联、增量变更
    weiwan-persistence/    # SQLite、迁移、缓存、备份导入导出
    weiwan-lyrics/         # LRC 解析、嵌入/侧车歌词、Provider
    weiwan-online-metadata/ # 可选联网查询接口、限流、候选打分
    weiwan-playback/       # 跨平台播放命令与事件协议
    weiwan-windows/        # Windows 文件访问、音频及系统媒体集成
    weiwan-android/        # Rust 侧 Android Bridge / URI 适配
  ui/
    shared/                # Slint 组件、主题、桌面/手机布局；默认主题 Sage Paper
  apps/
    windows/               # Windows 入口，输出 Weiwan.exe
    android/               # 应用名「未完」，applicationId app.weiwan.player；Gradle/Kotlin Media3 Service/NativeActivity 包装
  tests/
  docs/
    architecture.md
    decisions/             # ADR 技术决策记录
    performance.md
```

结构可按编译要求调整，但必须保持**UI、业务规则、媒体播放引擎**解耦，禁止将实际播放生命周期绑定到 Android 的 Activity/Slint 页面。

### 1.3 跨平台统一播放接口

至少抽象：`load(source, queue, index)`、`play()`、`pause()`、`stop()`、`seek(position)`、`next()`、`previous()`、`setVolume(value)`、`setRepeatMode(mode)`、`setShuffle(enabled)`、`getState()`、`subscribeEvents()`。

状态必须包含：`Idle / Loading / Playing / Paused / Buffering(如适用) / Ended / Error`，当前 Track ID、位置、时长、播放队列索引、错误分类。以**音频引擎的实际状态**为准，UI 只是订阅者。跨 JNI/线程的更新不能阻塞实时音频回调。

## 2. 功能需求（P0）

### FR-01 本地音乐库导入与扫描
- Windows：选择一个或多个目录；递归扫描；扫描期间可取消；显示扫描进度和错误数。
- Android：支持基于 MediaStore 的音频发现与用户授权目录的 SAF 导入；处理 `content://`、权限失效和存储设备移除。选择目录的权限遵循系统授权模型。
- 不上传文件，扫描时不修改文件。
- 识别常见扩展名及真实容器：**MP3、FLAC、M4A/AAC、WAV、Ogg/Vorbis、Opus** 为目标格式；逐平台列出通过测试的解码器与例外，必要时加入明确的兼容层，严禁悄悄将不支持的文件显示为可播放。
- 读取歌名、歌手、专辑、专辑艺术家、曲号、碟号、发行年份、流派、时长、采样率、比特率及内嵌封面（有则显示）。
- 增量扫描：按来源标识、文件大小、修改时间及必要的轻量内容指纹判断变化；新增/变更/缺失分别处理。不得每次启动对整库做完整哈希。
- 文件短暂不可用时标记 `missing`，保留 Track、歌单引用与用户修正；支持重新定位。文件更名/搬家后尽量找回同一 Track ID；不允许仅靠文件名识别身份。
- 重复文件先显示重复候选，绝不自动删除或合并。
- 扫描不能卡 UI 或音频线程；使用批次提交数据库，允许暂停和取消。

### FR-02 元数据与封面
- 显示优先级：**用户覆盖值 > 文件内嵌标签 > 联网补全值 > 文件名回退**。
- 必须保存原始值、来源、用户覆盖值；在线查询不可静默覆盖原始标签或用户修正。
- 缺字段从文件名推断时只作为候选，不能把猜测写回源文件。
- 封面优先级：用户手选 > 内嵌 > 同目录约定文件（如 `cover.jpg`）> 已确认在线匹配 > 默认占位。
- 展示封面缩略图，不在列表中解码原始超大图片；缓存有大小上限和 LRU 清理。
- P0 支持用户手动修改软件内显示的歌名、歌手、专辑、封面，随时可重置到文件原值。
- P1 再提供谨慎的“写回音频文件标签”功能：显式操作、备份、失败回滚和格式兼容测试。

### FR-03 音乐库浏览与搜索
- 导航：全部歌曲、歌手、专辑、文件夹、收藏、歌单、最近播放。
- 列表排序：歌名、歌手、专辑、时长、添加时间、曲号；能按文件夹或专辑筛选。
- 即时搜索歌曲名、歌手、专辑，支持中文、日文、英文及特殊字符；P1 支持中文拼音/首字母。
- 大型列表必须虚拟化，禁止一次创建成千上万个 UI 行节点。
- 允许打开文件所在位置（Windows）或查看来源信息（Android）。

### FR-04 播放与播放队列
- 基础控制：播放/暂停、上下首、拖动进度、音量、静音、顺序/列表循环/单曲循环/随机。
- **播放队列独立于歌单**：支持“播放下一首”“添加到队列”“移除”“拖动排序”“清空”；临时插歌后应继续原队列。
- 播放状态/队列/当前位置定期安全持久化，应用正常重启后恢复；默认不在用户未操作时突然自动外放。
- 无损切歌逻辑：前一首结束自动播下一首，发生文件缺失或解码失败时提示并允许跳过，不能让整个播放器崩溃。
- P0 预留 Gapless 的接口与测试；对可可靠实现的格式启用。对含编码器延迟或尾部填充的格式，必须按实际解码器能力明确记录支持情况。
- 音频输出不由 UI 刷新驱动，禁止在实时音频回调内做磁盘访问、数据库事务、网络请求或复杂内存分配。

### FR-05 歌单、收藏与数据迁移
- 新建/重命名/删除歌单；向歌单增删曲目、手动排序；收藏/取消收藏。
- Track 使用持久 UUID；歌单引用 Track ID，而非仅靠绝对路径。
- 支持导入/导出 M3U8（适合具备可访问路径的场景）和应用自有 JSON（保留歌单、收藏、修正值及尽可能多的重定位线索）。
- 导出备份不包含用户的音频二进制；导入先做预览和冲突处理，不能无提示覆盖现有数据库。
- SQLite 数据库使用版本迁移；迁移失败时备份旧库并提示恢复。

### FR-06 歌词
- 支持普通歌词、`.lrc` 逐行时间戳、offset、双时间戳、多语言文本和无歌词状态。
- 默认查找：**用户明确选择的歌词 > 同目录同名 LRC > 音频内嵌歌词 > 本地已确认缓存 > 联网搜索候选**。
- 歌词随播放进度高亮并允许点击歌词定位；普通歌词可滚动浏览。
- 联网歌词只在用户明确允许时查询；允许禁用 Provider、手动选候选、取消匹配、清空缓存。
- 下载歌词写入应用缓存；P1 才允许主动导出为音频旁的 `.lrc` 文件。

### FR-07 桌面系统集成（Windows）
- 最小化/关闭窗口行为可设置：退出、最小化、后台继续播放；不强制常驻托盘。
- 支持系统媒体快捷键、耳机多媒体按钮，尽量接入 Windows 系统媒体会话，显示标题和封面。
- 默认跟随系统输出设备；设备断开/切换时正确恢复或暂停，避免意外外放。
- 正确处理休眠/唤醒、设备独占失败、文件被占用等情形。

### FR-08 Android 息屏与后台播放
- **必须使用 AndroidX Media3 ExoPlayer + MediaSessionService 或 MediaLibraryService**；Player 与 MediaSession 在 Service 中，不由 Activity 生命周期持有。
- 根据当前 Android 版本声明媒体前台服务类型、权限与通知；正在播放时显示系统媒体通知，提供锁屏和蓝牙耳机控制。
- 熄屏、切换其他 App、从最近任务列表划掉界面时：按 Media3 官方推荐生命周期，正常播放在允许的系统状态下继续；停止播放后及时释放服务/音频资源。
- 处理音频焦点（来电、导航、其他 App 请求）、蓝牙断开/有线耳机拔出、播放异常、音频输出设备变化。耳机断开时默认暂停，避免意外外放。
- 支持用户在通知栏暂停、播放、上下首，状态和封面正确同步。
- 息屏时 Slint UI 不轮询、不持续重绘；播放进度由音频引擎维护。
- 优先研究 Android Audio Offload，但作为 P1 优化，并验证与 gapless、均衡器、音量处理的兼容。
- 不使用无意义的后台心跳、定时唤醒、无障碍权限或“永久保活”技巧；被用户强行停止、权限撤销、系统回收后的恢复按官方机制处理。

### FR-09 设置与故障反馈
- 设置项：音乐目录、自动增量扫描、联网补全开关、歌词来源、缓存上限、音频输出（支持时）、主题缩放、退出行为、数据导出。
- 错误要面向用户：文件不存在、权限不足、格式不支持、解码失败、网络超时、歌词无结果等分别提示；提供重试或定位操作。
- 日志默认保存在本机且可清理；不记录不必要的路径/个人信息到网络；可导出诊断日志。

## 3. 在线元数据与歌词 Provider（P1，接口在 P0 预留）

- LRCLIB：查询普通/同步歌词；使用有标识的 User-Agent，遵守 `429` 和 `Retry-After`；候选按歌名、歌手、专辑、时长评分；不可仅凭同名就自动强制匹配。
- MusicBrainz：补充录音版本、发行与专辑信息；请求速率**不超过每秒 1 次**，设置可识别 User-Agent。
- Cover Art Archive：根据确认的 MusicBrainz release MBID 请求封面；缓存缩略图，避免重复下载。
- Provider 统一实现 `search() / getDetail() / getLyrics() / getArtwork()` 的能力子集，单个 Provider 故障不能阻塞本地播放。
- 对中文/日文歌曲允许查看多个候选并手动匹配；记录来源、匹配时间和用户确认状态。
- 不做“打开软件就为全部曲目自动发起上万次请求”；批量补全必须显式触发、可取消、有限流。
- **版权与服务条款**：API 可访问不代表歌词文本可任意再分发；只做私人本地缓存，发布前复核各 Provider 条款和授权。

## 4. UI / UX 设计规范：Sage Paper

### 4.1 风格目标
借鉴现代出版物的书页排版感：**暖纸色 + 低饱和浅绿 + 深墨绿 + 大量留白**。参照 Anthropic 风格的克制、可读性和编辑式排版语言，但不复制其品牌标识或页面设计。**少卡片、少阴影、少圆角、少渐变**；用对齐、字重、间距、细线分区。

### 4.2 设计 Tokens

| 变量 | 色值 | 用途 |
| --- | --- | --- |
| `paper` | `#F5F1E7` | 主背景（温暖纸页白） |
| `surface` | `#FAF8F1` | 少量浮层、输入区域 |
| `sage-light` | `#DDE8D8` | 选中行、轻交互状态 |
| `sage` | `#55745D` | 播放按钮、进度、强调 |
| `ink` | `#303A31` | 主文字 |
| `muted` | `#72776E` | 次级文字 |
| `rule` | `#D5D8CE` | 分隔线、边界 |
| `danger` | `#A45145` | 删除/错误操作 |

- 基础间距使用 4/8/12/16/24/32 px 系统；尽量使用细分隔线而不是大块浮卡。
- 默认正文使用系统可用的中文/日文无衬线字体；大标题可选衬线字体但必须有 CJK 回退；**禁止为视觉效果强制打包数十 MB 的字库**。
- 封面是主要视觉元素，不使用持续变化的模糊背景、音频频谱或大面积粒子动画。
- 交互态符合可访问性要求：可见焦点、清楚的选中态、足够文字对比度；Android 触控目标建议 ≥48dp。

### 4.3 页面
**Windows**：左侧窄导航（音乐库/专辑/歌手/文件夹/收藏/歌单）、中间主体（表格或专辑列表）、底部固定播放栏；歌词和队列可作为独立侧栏/页面。桌面尺寸可缩放，窗口缩小时减少列数。

**Android**：底部导航或简洁主菜单；音乐库、搜索、歌单、正在播放四类主要入口；迷你播放器固定在底部导航之上；全屏播放页显示封面、歌词、队列；考虑刘海/手势导航安全区域。

### 4.4 交互原则
- 打开即进入上次音乐库位置；无启动广告、欢迎向导、强制联网。
- 切换音乐、收藏、加入队列都有直观反馈，但不要为每个操作弹窗。
- 文件不存在和权限丢失时，在对应歌曲位置提供提示和重新定位入口，不要粗暴删除其歌单位置。

## 5. 非功能需求：资源、稳定性与测试

### NFR-01 性能规则
- 使用 Release 构建评估，明确 OS、设备型号、音频格式、曲库数量、统计时间、监控工具；不要比较 Debug 数据。
- 首次目标以**10,000 首歌曲**、不少于 1,000 张专辑、混合中文/英文/日文曲库进行列表与搜索压力测试。
- 不在 UI 线程解析整首音乐、计算哈希、遍历全盘或进行数据库长事务。
- 所有列表虚拟化；封面缩略图缓存有大小上限（首版默认建议 128 MB 磁盘缓存、可配置）；大图像异步解码。
- 播放进度 UI 可见时以约 4 Hz 或必要事件刷新；后台/息屏时停止无用的 UI 定时器、图形动画与重绘。
- 不常驻扫描进程；文件监控支持时采用 OS 事件，缺失时在用户打开应用/手动刷新时增量扫描。

### NFR-02 暂定性能目标（M0 实测后冻结）
- Windows：10k 曲库已索引情况下，普通搜索/筛选应流畅；目标交互反馈 <300ms（p95，参考测试机）；**静置 CPU 平均 <1%**（无扫描、无播放、窗口可见）。
- Windows：空闲常驻内存目标 ≤120 MB；播放时目标 ≤180 MB（参考测试机与渲染器，软目标，不能牺牲稳定性或 Unicode 正确性）。
- Android：正在息屏播放时，不进行 UI 帧渲染或周期性库扫描；记录 PSS/CPU/电池消耗并与最小 Media3 样例对照；不事先编造统一 PSS 上限。
- Windows/Android：播放连续 2 小时无崩溃、无音频线程阻塞；内存曲线稳定，无持续增长性泄漏；文件切换异常可恢复。
- 若上述目标实测不达标，必须提供性能报告、热点分析和降级/优化方案，不能只称“框架比较轻量”。

### NFR-03 格式与系统测试矩阵
- 音频：MP3 CBR/VBR、FLAC、AAC in M4A、WAV、Ogg Vorbis、Opus；含中文/日文/emoji 文件名，缺标签、错标签、嵌入封面，损坏文件、零字节文件、大封面。
- 音频行为：暂停、快进、随机、连续切歌、文件突然移除、设备切换、采样率变化、编码格式混合播放。
- Windows：无蓝牙/蓝牙 SBC、AAC（系统支持时）、USB DAC 或有线声卡；休眠/唤醒，关闭窗口继续/停止播放。
- Android：屏幕锁定 60 分钟、切换应用、通知栏操作、耳机按钮、蓝牙断开、来电/导航音频焦点、存储权限撤销、SAF 目录取消授权、近期任务划除；Android 8/主流较新版本验证，并至少验证一台较激进的国产 Android 厂商设备。
- 正式测试标记操作系统强制停止/厂商系统极端限制的行为与恢复方式；不要以“永久保活”作为需求。

## 6. 数据模型与一致性约束

至少包含以下实体（字段可扩展，必须写迁移）：

```text
Track(
  id: UUID,
  source_kind: windows_path | android_uri,
  source_locator: String,
  source_stable_key?: String,
  file_size?: u64, modified_at?: Timestamp, fingerprint?: String,
  duration_ms?: u64, codec?: String, sample_rate?: u32,
  status: available | missing | unsupported | error,
  created_at, last_seen_at
)
TrackTagOriginal(track_id, title?, artist?, album?, album_artist?, disc?, track_no?, year?, genre?, ...)
TrackOverride(track_id, field_name, value, changed_at)
OnlineMatch(track_id, provider, provider_id, confidence, user_confirmed, fetched_at)
Artwork(track_id?, album_key?, source, cache_key, width?, height?)
Lyrics(track_id, source, kind: plain | lrc, content_or_cache_ref, user_confirmed)
Playlist(id: UUID, name, created_at, updated_at)
PlaylistItem(id, playlist_id, track_id, position)
Favorite(track_id, created_at)
PlaybackSnapshot(queue_items, queue_index, track_id, position_ms, repeat_mode, shuffle_seed?, saved_at)
SchemaVersion(version)
```

实现约束：
- `Track.id` 不随文件更名或所在目录变化而改变；`source_locator` 是定位信息，不是业务主键。
- 物理重复文件可以拥有不同 Track ID；未来提供可控合并，而非静默合并。
- Android `content://` 的权限和可访问性需要通过平台桥验证，Rust 核心不可以把它当作普通绝对路径 `open()`。
- 引用缺失的 Track 仍保留，直到用户主动移除或确认清理。
- 数据库 schema version 随发行版本迁移；迁移失败不能损坏唯一的库文件。

## 7. Agent 开发计划与阶段验收

### M0：技术可行性验证（**先做，严格门禁**）
交付：
1. Windows Slint Release 示例：1,000–10,000 个虚拟化歌曲行、CJK 字体、缩略图、搜索、播放栏；收集内存、CPU、GPU 占用。
2. Android Slint + Kotlin + Media3 最小闭环：播放本地授权文件，锁屏持续播放、通知栏切歌、耳机按键、切换应用和返回 UI 状态同步。
3. Android Gradle + Rust/JNI 打包链路验证；优先使用 arm64-v8a。
4. ADR：框架、渲染器、Android Activity/Service 集成、构建依赖、许可选择、初步性能基线与风险。

**M0 不通过时禁止大规模开发 UI。** 记录具体失败和备选方案；禁止用没有测量的“应该很轻量”直接过门禁。

### M1：Windows 可用 MVP
实现：库扫描、标签读取、专辑/歌手/文件夹/歌曲浏览、播放/暂停/切歌、队列、随机循环、收藏歌单、LRC、持久化、错误处理、UI 主题。交付可运行的 Release 程序（优先便携版）、最少 1,000 曲测试结果及运行说明。

### M2：Android 可用 MVP
复用共享业务和 UI，接入 MediaStore/SAF、Media3 前台服务、锁屏通知及耳机控制；完成权限失效恢复、息屏播放、Android 生命周期测试；交付可安装的 APK 与设备测试表。

### M3：可靠性与精细体验
完整增量扫描/文件移动重定位、导入导出、歌词/元信息 API、歌词匹配确认、在线缓存/限流、性能基准和泄漏排查；继续改进 Gapless。

### M4：按收益排序的可选优化
ReplayGain（优先支持内嵌 RG 标签及专辑模式）、Audio Offload、拼音索引、可控标签写回、音频指纹识别、Crossfade、均衡器、智能歌单等。不得拖慢 M0–M2 完成。

## 8. P0 验收清单（Definition of Done）

- [ ] Windows 可以导入文件夹，离线播放实际音频，关闭/重启后音乐库和歌单仍在。
- [ ] Windows UI 符合 Sage Paper 基础色板；列表滚动流畅，CJK/特殊字符正确，卡片和阴影使用克制。
- [ ] 产品显示名为「未完」，英文标识为 Weiwan；仓库名为 `weiwan`，Windows 产物为 `Weiwan.exe`，Android `applicationId` 为 `app.weiwan.player`，Sage Paper 仅用于主题。
- [ ] 至少 MP3、FLAC、AAC/M4A、WAV 可在目标平台实测播放；其余目标格式有明确支持/不支持测试结果与实现计划。
- [ ] 用户手动修正的元数据不会被重新扫描或在线补全覆盖；软件不会未经确认写回源文件。
- [ ] 歌单与播放队列可分别编辑；重启恢复；缺失文件不导致歌单丢失或崩溃。
- [ ] 本地 LRC 和嵌入歌词能正确解析与同步；无网络可以使用本地数据。
- [ ] Android 最小可用版本可选择或发现本地音乐，息屏、切换应用时持续播放，并可通过通知栏及耳机按键操作。
- [ ] Android 正确处理耳机拔出、音频焦点及媒体服务释放；停止播放后不无意义保活。
- [ ] 对 10k 曲库测试内存、CPU、搜索响应和滚动性能，附数据、测试方法和未达标原因。
- [ ] 提供 Windows 构建说明、Android 构建说明、源代码、自动化测试和明确的已知问题列表。

## 9. Agent 执行指令

1. **先阅读本规格，确认命名约定并实现 M0。** 以 `weiwan/` 作为仓库根目录，应用名为「未完 / Weiwan」，`weiwan` 是仓库名称；不再询问命名。不要一口气生成完整应用而忽略 Android 服务验证、许可证或真实性能。
2. 开始前输出简短的模块架构图（文本即可）、计划、关键技术风险和选择理由；然后直接实施可执行代码。
3. 每个里程碑结束时更新 `docs/progress.md`：已完成、构建/测试命令、测量结果、已知限制、下一步。
4. 遇到接口/库版本不确定时查询**官方文档或源码**，记录已验证版本；不能编造支持情况，不能用空函数或假数据伪装完成功能。
5. 编写基本单元测试（LRC 时间解析、字段优先级、歌单/队列规则、缺失文件与重定位、数据库迁移），对扫描和播放器提供集成测试。
6. 优先最少依赖和清晰模块边界。引入大型图形、多媒体或网络依赖时，记录增加的构建体积、内存代价及必要性。
7. 对破坏性操作（修改源文件、清库、覆盖备份）必须二次确认；其余合理实现细节可自行决定并写 ADR。
8. 如果当前执行环境缺少 Android SDK/NDK 或设备，可以先完成可编译的代码和自动化测试，明确列出未在真机验证的场景，**不得声称通过真实设备测试**。

## 10. 官方技术资料（实现时应复核当前版本）

- Slint Android：https://docs.slint.dev/latest/docs/slint/guide/platforms/mobile/android/
- Slint 渲染器：https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/
- Slint 授权：https://slint.dev/pricing/
- Android Media3 后台播放：https://developer.android.com/media/media3/session/background-playback
- Android 媒体访问权限：https://developer.android.com/about/versions/13/behavior-changes-13
- Media3 ExoPlayer：https://developer.android.com/media/media3/exoplayer
- Symphonia：https://docs.rs/symphonia/latest/symphonia/
- LRCLIB API：https://lrclib.net/docs
- MusicBrainz API：https://musicbrainz.org/doc/MusicBrainz_API
- MusicBrainz 限流：https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting

---

**最终产品判断标准：未完（Weiwan）即使断网、服务商停摆或数年后重新安装，用户仍然能方便地播放与管理自己的音乐文件；而在 Android 息屏时，它表现得像一个尽量安静、省电的音频服务，不像一个一直运行的图形应用。**
