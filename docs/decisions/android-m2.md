# Android M2 可用版 0.3.0

M2 将手机界面接入与 Windows 共用的本地曲库、浏览、队列、备份和封面缓存。应用 ID 为 `app.weiwan.player`，最低 API 26，目标 API 35。两个 Release 包均由本机开发密钥签名。[安装和构建](../../README.md#android)

| 用途 | `target/` 下的安装包 | 原生架构 | 签名后大小 |
| --- | --- | --- | --- |
| 手机安装 | `Weiwan-M2-android.apk` | arm64-v8a | 11.09 MiB（11,626,400 字节） |
| 测试验收 | `Weiwan-M2-android-acceptance.apk` | arm64-v8a、x86_64 | 21.47 MiB（22,514,577 字节） |

原双架构包为 47.20 MiB，两份未压缩的原生库占 43.39 MiB。现在 APK 压缩原生库，R8 移除未使用的字节码和资源，`classes.dex` 在包内从 3.25 MiB 降到 0.71 MiB。安装时 Android 会解压设备使用的原生库，arm64 库展开后为 21.05 MiB。[Android 原生库压缩说明](https://developer.android.com/guide/practices/page-sizes)

两个成品均通过 APK v2 签名和架构检查。已从手机包的 DEX 核对 Rust 按名称调用的字体、解码、曲库通知和 Activity 命令入口。此次 Android 14 播放短测的 ADB 输出回读在 166 秒时超时，精简版的播放结果待补验。

## 曲库、权限与系统播放

- 首次授权后由用户选择音乐目录。选择器从内部存储开始，支持面包屑、勾选多个目录、推荐 `Music` 与 `音乐`。Rust 按批次保存扫描结果。回到前台距上次扫描超过十分钟时，可按设置增量更新。撤权和目录消失会保留曲目 ID、歌单、收藏和用户修正。[Android 文件访问](https://developer.android.com/training/data-storage/manage-all-files)
- Android 应用私有目录保存 SQLite、用户封面及缩略图。导入歌词或封面时通过系统文件选择器授权读取一个文件。备份与歌单导出由系统选择写入位置。APK 的合并清单移除了 `INTERNET` 权限。
- `PlayerApplication` 初始化进程级 Rust 队列。Activity 连接 MediaController，MediaSessionService 独立持有 ExoPlayer。每次队列结构变化保存完整队列，切歌、Seek、暂停和播放中每十秒仅保存当前项及位置。重启恢复为暂停，通知卡可重新创建界面。[Media3 后台播放](https://developer.android.com/media/media3/session/background-playback)
- 系统媒体项用 Rust 队列项的 UUID 标识。镜像最多 65 项，在距窗口端点 8 项时补充。窗口内切歌直接 Seek，多次添加同一首歌的队列项各自拥有标识。插播、移除或拖动即将播放的条目时保留当前解码器。前台播放进度按 250 ms 采样，文字和迷你进度线按秒更新。界面隐藏时取消歌词计时和界面刷新。
- Android 8.0 有些设备具备系统 FLAC 读取能力，却没有单独的 FLAC MediaCodec。扫描探测实际能力。需要时由系统 MediaExtractor 分块提供 PCM，Media3 从可 Seek 的 RF64 音频流播放，无需生成整首解码文件。其他设备使用 Media3 常规的 FLAC 路径。[Media3 格式支持](https://developer.android.com/media/media3/exoplayer/supported-formats)

## 设备测试表

2026-12-02，全部测试使用无窗口 x86_64 模拟器和 Release APK。手机界面另有 360 × 780 与 412 × 915 两档逻辑尺寸的双主题离屏截图。

| 环境 | 实际操作 | 结果 |
| --- | --- | --- |
| Android 8.0 / API 26，Google APIs，OSR1.180418.026 | 在系统弹框授权，选择 `Music/夜航`，播放 MP3 和含嵌入封面的 FLAC | 中文名称、内嵌图像和播放状态正常。该系统使用 FLAC 兼容路径，拖至 1:23:15 后暂停，系统会话回读 4,995,495 ms。 |
| Android 8.0 / API 26，音频焦点 | 播放 FLAC 时模拟来电，查询 MediaSession，挂断后再查询。播放中发送系统 `AUDIO_BECOMING_NOISY` 广播 | 来电暂停，挂断后从原位置继续。输出断开广播播发后保持暂停。 |
| Android 10 / API 29，AOSP，QSR1.210820.001 | 拒绝后再授权，勾选推荐 `Music` 与 `Download/音乐验收`。建歌单 Evening、收藏一首歌，再将其显示标题改为“微光M2” | 扫出 7 首，首次点击即可播放。读权限被系统撤销后 7 首均标为不可用，歌单仍可查看。从应用进入系统设置重新授权后，7 首恢复，歌单项 UUID、收藏和标题修正一致。 |
| Android 10 / API 29，目录失效 | 将上述测试目录暂时移开并重扫，再放回原处 | 顶部出现目录错误，7 首原有文件标为不可用。恢复后只有 M3U8 中原先就缺失的那一项继续标为不可用。 |
| Android 10 / API 29，输入、备份与歌单 | Fcitx5 0.1.3 的拼音候选提交“微光”。通过系统文件选择器导出并重新合并 JSON，内置选择器导入含相对路径的 M3U8 | 搜索返回“微光M2”。备份预览显示 7 首、1 个歌单、1 个收藏和 1 项修正。合并后各保留一份。M3U8 跨父目录的路径匹配既有曲目，重复项去重，缺失项按原顺序保留。 |
| Android 10 / API 29，万首曲库 | 在原有两根目录中加入 1,000 张专辑，每张十首、每首两分钟的静音 FLAC，含中日文、英文和 emoji 文件名。手动扫描、暂停、取消及重扫 | 首次导入 10,000 个文件。扫描中可见已发现 3,000 首，另一次在第 2,000 首暂停，原有记录始终可用。系统媒体队列大小保持 65。 |
| Android 14 / API 34，Google Play，UE1A.230829.036.A4 | 从应用进入“所有文件访问权限”设置，允许后选择 `Music` 与 `音乐`，播放 `音乐/夜航` 的样本 | 读取 MP3、FLAC、中文侧车歌词和译文、目录封面。移除 Activity 后用系统媒体键上一首、下一首及暂停，从媒体通知点回后重新显示当前曲目。 |
| Android 14 / API 34，授权恢复 | 撤销所有文件访问权限后启动，通过错误横幅回到系统设置重新允许 | 库中恢复两首歌，再点《微光》后系统媒体会话进入 Playing。[撤权界面](../screenshots/m2/android-api34-storage-revoked.png) |
| Android 8.0 / API 26，失败恢复 | 在可用 MP3 与 FLAC 之间加入五个缺失项，启动后切向第一个缺失项。在系统选择器中向原 MP3 导入自定义 LRC | 第五次失败时停止并显示对应曲名和原因。随后切到 FLAC 可以继续播放。导入的歌词保存在原 MP3 的数据库记录中。[连续失败提示](../screenshots/m2/android-api26-missing-tracks.png) |

M2 当时的息屏记录为 API 26 约 61 分钟、API 29 约 40 分钟、API 34 约 93 分钟，后两组按要求提前结束。今后的单项测试最多 3 分钟。[历史采样与内存曲线](../performance.md#m2-android-release)

Android 10 的旧 ADB `media dispatch` 命令发送空包名，触发 Media3 的控制器识别异常，进程重启。日常复验在息屏采样结束后唤醒测试设备，再经 Android 普通媒体键路径暂停。普通媒体键在万首队列上已完成双向切歌测试。改用普通媒体键的一分钟息屏验收通过，脚本耗时 66 秒，暂停回读 2,491,438 ms。[Media3 上游问题 #3214](https://github.com/androidx/media/issues/3214)

实体手机按约定留待补验。实体耳机的单击与双击、蓝牙断开和系统后台策略在用户的 Android 17 手机上短测。模拟器中的媒体键、音频焦点和系统断开广播分别记录。

万首样本使用 FFmpeg 生成的 120 秒、8 kHz 单声道静音 FLAC。每张专辑有相同的专辑标签和十个独立文件，专辑名为 Batch0000 至 Batch0999。手机上的实际目录为 `Music/千张专辑`。另外七个格式样本存放在 `Download/音乐验收`。两个目录都在临时模拟器中。

万首队列另行实测连续 70 次下一首与 48 次上一首，逻辑索引依次为 69、139、91。系统会话继续播放，窗口始终为 65 项。暂停时记录了 35,820 ms，覆盖安装后冷启动恢复到同一曲目、同一位置，并保持暂停。再向万首队列插播《长夜》时，当前项继续播放。按下一首后进入《长夜》，逻辑队列共 10,008 项。

### 12 月 3 日复审

- Android 14 模拟器中，将暂停的 Alpha 移出音乐目录并重扫。冷启动后，迷你播放器可切到 Beta。把文件放回并重扫后，同一队列能再次播放 Alpha。播放时修改标题并切到后台，系统媒体卡更新为 LiveAlpha，当前队列项和播放状态保持一致。
- 在两首可播放文件之间插入六个缺失项，自动跳过停在第五项。手动切到第六项后再点播放，播放器跳过它并播放 Beta。
- 在歌单弹窗输入名称后保存，立即打开新歌单菜单即可导出。系统文件选择器写出了有效的空 M3U8，系统返回键回到歌单列表。移除曲目时，提示条位于迷你播放器上方，点“撤销”后曲数由 7 恢复为 8。[撤销实测截图](../screenshots/m2/android-api34-snackbar-undo.png)
- 对 Release 的原生库使用无法打开的数据库路径，六个媒体及文档 JNI 入口均安全返回。独立扫描线程的回归测试验证了暂停期间收藏与播放位置可落盘，恢复扫描后仍保留同一曲目 ID 和平台解码探测结果。

### 中文显示、安全区与搜索

Android 12 及以上使用系统文字排版接口取得简体中文实际使用的字体文件和 TTC 字体索引，供 Slint 绘制标题、正文及输入文字。APK 沿用设备字库。[Android 文字排版接口](https://developer.android.com/reference/android/graphics/text/TextRunShaper)

Android 14 模拟器开启高开孔和手势导航，在 1080 × 2400、420 dpi 下回读到状态栏下沿 128 px、手势区上沿 2337 px。首次使用页的“音乐库”“专辑”“文件夹”和授权说明均能完整显示。搜索页初入时键盘收起，点击输入框后弹出。输入 `weiwan` 后按系统返回键收起键盘，切到音乐库再回来，查询仍在，键盘保持收起。整项含冷启动和截图回读共 130 秒。[音乐库实测图](../screenshots/m2/android-api34-library-safe-area.png) · [返回搜索页实测图](../screenshots/m2/android-api34-search-idle.png)

## 音频样本

| 样本 | 设备及结果 |
| --- | --- |
| MP3、FLAC | API 26、29、34 均进入系统 Playing。API 26 的 FLAC 另验证了长文件 Seek。 |
| AAC-LC / M4A、Ogg Vorbis、Opus、PCM WAV | API 29 按曲逐一播放，分别回读到对应标题和系统 Playing 状态。 |
| ALAC / M4A | API 29 镜像未提供所需解码能力，列表标为“不支持”。 |

## 复验

在 PowerShell 7 的仓库根目录运行。日常选一台 Android 14 或 16 模拟器。先播放本地曲目并息屏，脚本默认观察 1 分钟，再唤醒、暂停并回读实际进度。`-Minutes` 接受 1–3，选择 3 时会为回读预留时间。包括 ADB 等待在内，整项最多 180 秒。

```powershell
./tools/package-android.ps1 -Acceptance
./apps/android/gradlew.bat -p apps/android testDebugUnitTest -x buildRust
cargo test --locked --manifest-path crates/weiwan-android/Cargo.toml
cargo test --locked --release --workspace
./tools/ui-lint.ps1
./target/release/ui-gallery.exe --all --layout mobile --out ./docs/screenshots/m2
./tools/tests/android-background.ps1 -Serial <设备序列号> -OutCsv ./target/android-background.csv
```

实测原图、Gallery 样例与后台采样分别见 [M2 截图](../screenshots/m2) 和 [性能记录](../performance.md)。
