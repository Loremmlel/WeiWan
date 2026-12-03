# 开发进度

## M2 · Android 可用版 0.3.0

手机安装包 `target/Weiwan-M2-android.apk` 只含 arm64-v8a，另有同时支持 arm64-v8a 和 x86_64 的验收包。两者均支持 API 26 及以上。手机界面已接入实际曲库、播放队列、收藏、最近播放和歌单。封面、歌词、元数据修正、M3U8 及 JSON 备份与 Windows 共用业务实现。[安装和构建](../README.md#android)

| 验收项 | 结果 |
| --- | --- |
| 导入和权限恢复 | API 26、29 实测存储权限弹框，API 34 实测所有文件访问设置。选择器支持推荐目录、中文子目录、多选和增量扫描。撤权或目录被移开时，仍可查看歌单，重新授权或恢复目录后可继续播放。 |
| 系统与生命周期 | Media3 前台服务提供系统媒体卡及媒体键控制。移除 Activity 后仍能切歌、暂停并从通知返回。来电和输出断开广播已通过模拟器实测。具体机型、息屏观测及实机补验项见 [设备测试表](decisions/android-m2.md)。 |
| 交互与数据 | 实测中文拼音候选提交、歌词和译文、长音频 Seek、歌单内长按手柄拖动、JSON 备份预览及合并、带重复或缺失项的相对路径 M3U8。 |
| 万首队列 | 10,000 首、1,000 张专辑加入已有曲库后，媒体服务只维护 65 项。连续 70 次下一首和 48 次上一首分别从索引 69 到 139、再到 91。冷启动恢复同一队列项和 35,820 ms 的暂停位置。 |
| 截图 | 手机 Gallery 23 个页面状态和 1 页组件，每页覆盖两组尺寸与两种主题，共 96 张。桌面矩阵与交互样例 316 张，全量离屏输出 412 张。Git 保留代表页面及另行截取的模拟器原图。[M2 截图](screenshots/m2) |

M2 当时的息屏播放记录为 Android 8 约 61 分钟、Android 10 约 40 分钟、Android 14 约 93 分钟。后续按自用要求执行短测，默认观察 1 分钟，每个测试含回读最多 3 分钟。[原始记录](performance.md#m2-android-release)

Windows 继续使用 `E:\音乐`。实体耳机、蓝牙实际断连、系统后台限制和锁屏在用户的 Android 17 手机上短测。M2 交付到此停下。

12 月 3 日的 M2 复审修正了系统返回键焦点、扫描占用写库线程、数据库初始化失败时的 JNI 调用，以及曲库变更后系统播放队列的同步。歌单在保存成功后跳转，撤销提示避开迷你播放器。[定向复验记录](decisions/android-m2.md#12-月-3-日复审)

## M1 · Windows 可用版 0.2.0

Windows x64 便携包为 12.69 MiB，位于 `target/Weiwan-M1-windows-x64.zip`，解压后从 `Weiwan.exe` 启动。首次扫描采用 `E:\音乐`。应用支持歌曲、专辑、歌手、文件夹、收藏、最近播放、歌单浏览和全局搜索。运行命令及便携数据目录见仓库说明。[运行说明](../README.md#windows)

| 场景 | 验收记录 |
| --- | --- |
| 用户的音乐文件夹 | 在临时数据库中只读扫描出 62 首，58 首 FLAC、2 首 MP3、2 首 WAV。逐首打开并解码首包，62 首全部通过。其中 6 首使用多声道输入，回归验证覆盖声道掩码、左右声像和混音增益。 |
| 万首曲库 | 10,000 个有效 PCM 文件分属 1,000 张专辑，含中英日文和 emoji。审查修订后的首次扫描约 4.81 秒，原样重扫约 1.44 秒。独立打开并解码了其中 1,000 个不同文件。[性能记录](performance.md) |
| 重扫、迁移与持久化 | 收藏、歌单、曲序、歌词与显示修正可跨重启恢复。重新定位到已入库的同一文件可合并引用。移除根目录或音频缺失时，歌单保留相应记录。验证了未知旧库备份、未来版本保护、JSON 合并和替换前备份。 |
| 播放与队列 | 双击、播放全部和随机播放会按视图建立队列。连续插播、追加、跳转、拖动、清除接下来、撤销和三种循环模式都有对应的队列规则。Windows 恢复上次队列时保持暂停，并保留应用音量。相邻的 WAV / FLAC 可以共用输出流衔接。 |
| 歌词与标签 | 同名 LRC、导入歌词、ID3 USLT / SYLT 及通用内嵌文本均接入实际读取路径。覆盖多时间戳、翻译行、普通歌词和偏移。使用真实 MP3 容器测试了标错编码的 GBK 标签与 SYLT，同步检查了多歌手例外和旧编码样本。 |
| 原生桌面 | 在独立桌面启动真实便携 EXE，验证关闭到托盘后继续播放、第二次启动恢复原窗口、系统挂起消息使播放暂停，以及设置为退出后正常结束。在隐藏窗口通过系统媒体代理发出“下一首”，程序收到了回调。WinRT 回读了标题、歌手、专辑和播放状态。 |
| 两小时长播 | FLAC 音频探针在 WASAPI 共享端点连续输出，7,200.000 秒自然结束，退出码 0。启动一分钟后的工作集为 14.71–14.97 MiB。[内存曲线](performance/m1-playback-memory.png) |
| 后台连续切歌 | WAV / FLAC 在托盘中循环 20 分钟，记录了 436 次播放，工作集为 83.46–84.25 MiB。恢复窗口、暂停和退出均通过。 |
| 辅助技术 | 通过 Windows UI Automation 读取曲名和播放控件，输入搜索词并操作设置。播放栏和歌词等界面同时接受键盘快捷键。 |

常规 Windows 工作区的 39 项 Release 测试通过。万首语料、WASAPI、真实音乐文件夹、独立桌面和系统媒体代理另行实测。Clippy、Rust 格式检查、UI Lint 及其回归检查通过。Android 的两项独立逻辑测试通过，共享库通过 arm64-v8a Release 编译检查。最终便携 ZIP 已解压，在临时位置运行了其中的 EXE 及随附的 x64 运行库。

### M1 审查复核

- Windows 文件或父目录改变大小写后，扫描、排除目录、文件夹浏览和 M3U8 导入使用相同的路径匹配规则。连续重扫保留曲目 ID、收藏和歌单。重新定位使用扫描时的解码探测，独立文件丢失后仍可在歌曲页重新定位。
- 音频缓冲按完整声道帧写入和读取。预读线程只保留最新目标，输出设备报错保留重试位置。独立桌面的测试从播放同步歌词开始，最小化窗口直至跨过时间戳，还原后检查当前句以及下一次自动换句。
- 歌手页分别统计参与曲目和名下专辑。回归覆盖混合收藏多选、缺失年份和时长降序、搜索导航、编辑空标题、键盘焦点及导入后立即操作歌单。同步歌词覆盖前导换行、大小写偏移标签，以及误标 Latin1 的 GBK 文本。
- 自选封面随便携目录和 JSON 备份恢复。扫描跳过内嵌图像内容，可见条目按需读取。增量刷新保留其他曲目的缩略图，重新启动后也能按源文件的修改时间和大小直接复用磁盘缓存。
- 再审核覆盖三种场景。丢失单张托管封面后，JSON 备份仍可还原其余封面、收藏、歌单和标签修正。M3U8 导入遇到已入库的损坏文件时会保留该曲目的位置，继续导入其余歌曲。首次进入搜索总览或歌手详情时，专辑预览会在封面解码完成后原地更新。

### 截图与交互

桌面 Gallery 包含 38 个规范状态和一页组件，每页覆盖浅色、深色及四组尺寸 / DPI，共 312 张。另有已有的 Android M0 手机布局图和组件交互图，完整命令产出 340 张。Git 保留五张 M1 代表样例，其余可从夹具重建。[M1 截图](screenshots/m1)

| 自查项 | 检查内容 |
| --- | --- |
| 1–3、11，排版和窄窗 | 检查长标题、中日文、emoji、省略和表头对齐。修正侧栏歌单与最近播放重叠，详情页头随曲目滚动，窄窗将歌词放在封面和曲目信息下方。 |
| 4–7、10，颜色和组件 | 检查浅深两套主题、主按钮优先级、封面裁切、行间距和 Lucide 图标。播放、无数据和无法访问状态均纳入矩阵。 |
| 8–9、12，交互与文案 | 覆盖多选、当前曲、不可用及不支持行、空收藏、空歌单、队列抽屉、右键菜单和子菜单、编辑及删除确认、导入提示和撤销。UI Lint 检查颜色、字号、翻译入口和计时器。 |

### 复验命令

从仓库根目录使用 PowerShell 7。真实音乐目录验收使用临时 SQLite 数据库。Windows Shell 测试需在正常登录的 Windows 会话执行，并先退出已有的未完实例。

```powershell
./tools/package-windows.ps1
cargo test --locked --release --workspace
cargo test --locked --release -p weiwan-persistence --test catalog ten_thousand_files -- --ignored --nocapture
cargo test --locked --release -p weiwan-windows-app --bin Weiwan actual_default_music_index_and_decode -- --ignored --nocapture
cargo test --locked --release -p weiwan-windows-app --bin Weiwan real_search_and_sort_frame -- --ignored --nocapture
cargo test --locked --release -p weiwan-windows-app --bin Weiwan hidden_window_system_media_controls -- --ignored --nocapture
cargo test --locked --release -p weiwan-windows-app --test native_shell native_portable_shell_and_media -- --ignored --nocapture
cargo test --locked --release -p weiwan-windows-app --test native_shell hidden_portable_mixed_queue_soak -- --ignored --nocapture
cargo test --locked --release -p weiwan-playback --test windows_player -- --include-ignored
cargo clippy --locked --workspace --all-targets -- -D warnings
./tools/ui-lint.ps1
./tools/tests/ui-lint.ps1
cargo build --locked --release --bin ui-gallery
./target/release/ui-gallery.exe --all --out docs/screenshots/m1
```

Windows 的 Opus、显式 HE-AAC 和外接硬件兼容情况见格式矩阵。实体蓝牙耳机、USB DAC 的拔插和整机休眠仍待实机补验。Android M0 的实体手机项保留到设备可用时复验。[Windows 格式矩阵](decisions/windows-audio-m0.md) · [M1 实现决策](decisions/windows-m1.md)

本次交付停在 M1。下一阶段为 M2 Android 可用版。

## M0 · 技术可行性验证

验证日期为 2026-12-01。Windows 的真实音乐目录固定为 `E:\音乐`。Android 按本次约定先验模拟器，实体手机与耳机单列补验。可运行的 Windows x64 程序位于 `target/release/Weiwan.exe`，Android 两份开发签名 Release 包位于 `apps/android/build/outputs/m0/`。首轮 M0 产物分别为 18.38 MiB（Windows）、19.35 MiB（arm64-v8a）与 20.35 MiB（x86_64）。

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

首轮 Windows 工作区执行 `cargo test --locked --release --workspace`，5 项定向自动化测试通过。

### M0 审查修订

- **曲库与重扫。** 根目录不可读时显示错误；后代目录不可读时继续扫描其他歌曲。Windows 使用实际拒绝读取的 ACL 和指向父目录的 junction 做回归。重扫复用播放器与封面线程，按路径保留仍存在的队列项及播放位置，当前文件消失时清空播放栏。旧封面任务的结果带有扫描版本。
- **Windows 播放。** 开曲命令入队和工作线程开始处理之间，旧的队尾状态可能让 UI 多切一次；现在对外状态跟随最新请求。跳转失败可以继续使用原播放流。列表与网格缩略图分为 96 px、320 px。原内存数据保留为首轮基线，详见 [性能记录](performance.md)。
- **Android。** 修复队尾重播、选歌与重扫并发、旧 Activity 清理、JNI 局部引用释放及歌词正文内的方括号。滑窗数据在后台准备后，主线程按队列版本与当前项校验再应用。根页面返回进入后台。当前 JNI 桥沿用 0.21.1，Slint 的 Android 后端使用 0.22.4，依赖统一留待后续升级。具体的模拟器复验与独立 Rust、Kotlin 测试命令见 [Android 记录](decisions/android-m0.md)。
- **UI 与验收图片。** 离屏回归覆盖滑块按下与松开、列表和搜索框的 Enter、窄窗音量及焦点反馈。已刷新 108 张 Gallery 截图；Git 保留 3 张示例和 7 张模拟器实测图，其余 105 张由夹具按需生成。[Git 中的验收材料](../README.md#git-中的验收材料)

Windows 复审补了两项离屏回归。开曲或跳转进入 Loading 时，播放按钮保留原图标并立即禁用，引擎确认状态后恢复。已有曲库进入重扫或目录失效状态时，歌曲列表、表头和“播放全部”一同隐藏。有当前歌曲时，“重新扫描”使用次按钮样式。

修订后 Windows 工作区 17 项常规测试通过，另单独运行了 1 项需要实际 WASAPI 端点的静音集成测试。Android 独立的 2 项 Rust 测试与 1 项 Kotlin 滑窗测试通过。两个 Windows Release 入口、两种 Android ABI 均重新构建；工作区 Clippy（含所有测试目标）、两套 Rust 格式检查、UI Lint 与其回归样例均通过。

### 阶段结论与下一步

Windows 和 Android 模拟器上的 M0 验证完成，阶段停在此处。Android 系统媒体键的分发已验证。实体耳机、后台策略和真机锁屏按现行自用短测要求补验。API 34 的辅助技术树只暴露原生容器，TalkBack 下的组件语义需另行补足。Windows Opus 与 HE-AAC 的格式边界见音频 ADR。

M0 阶段报告后，Windows M1 已按用户指令启动。
