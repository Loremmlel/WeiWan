# M0 Android 平台验证

采用单进程架构。Slint 1.19.1 使用 NativeActivity 与 Skia，Kotlin 的 MediaSessionService 独立持有 Media3 1.9.2 ExoPlayer、媒体会话、音频焦点和本地播放唤醒锁。进程级 Rust 核心拥有逻辑播放顺序、当前项和只读扫描结果。Activity 用 MediaController 提交操作；系统通知和媒体键直接控制 Service。UI 重新创建后读取核心的最新状态，进入后台后停止向 UI 派发播放更新。

Android 使用与 Windows 相同的 `weiwan-library::scan`，只递归访问主存储的 `Music`、`音乐`。扫描和歌词/封面读取在工作线程运行。M0 展示选中曲目的第一行 UTF-8 侧车歌词，并把同目录封面 URI 交给 Media3；完整歌词同步与音乐库管理属于后续 MVP。

## 构建与运行

本次使用 Windows x64、JDK 21、Gradle 9.3.1、AGP 9.1.1、SDK 36、Build Tools 36.0.0、NDK 30.0.14904198、cargo-ndk 4.1.2。Android 最低 API 26，targetSdk 35，锁定竖屏。初次用 NDK r28 生成的库可链接，但在 API 29、34 加载时都缺少 Skia 预编译库需要的 libc++ 符号 `__hash_memory`。r30 提供该符号，构建增加 `--no-undefined` 让相同问题在链接阶段报错。

从仓库根目录执行以下 PowerShell 7 命令。设置 `ANDROID_HOME` 与 `JAVA_HOME` 后，Gradle 会为指定 ABI 构建、打包 Release Rust JNI 库。默认 ABI 是 arm64-v8a。显式的 `m0Probe` 开关启用压力夹具和测量日志，用本机调试证书签名 Release APK，供个人侧载验证。

```powershell
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
./apps/android/gradlew.bat -p apps/android assembleRelease -Pm0Probe=true -Pabis=arm64-v8a
adb install -r apps/android/build/outputs/apk/release/Weiwan-release.apk
adb shell am start -n app.weiwan.player/.PlayerActivity
```

模拟器构建把最后一个 Gradle 参数换为 `-Pabis=x86_64`。两份已构建的 APK 独立保存在 `apps/android/build/outputs/m0/`，均通过 Android SDK 的 `apksigner verify`。arm64-v8a 包为 20,302,850 字节（19.36 MiB），x86_64 包为 21,353,919 字节（20.36 MiB）。常规构建省略 `-Pm0Probe=true`，真实曲库没有压力夹具入口。

## 模拟器验证

| 项目 | 设备、操作和观察 |
| --- | --- |
| 新系统存储授权 | API 34，Pixel 5 配置、Google APIs Play Store x86_64、1080×2340、440 dpi、手势导航。点“授予权限”进入本应用的“所有文件访问权限”页，切换开关后返回，两首 MP3、一首 FLAC 出现在歌曲列表。 |
| 旧系统权限与字形 | API 29 的运行时 READ_EXTERNAL_STORAGE 弹框授权、撤销、重新授予后两首样本均可读。首版 API 29 中文显示方框，修复后对缺失脚本映射的系统字体集合补充系统 Noto Sans CJK 回退。汉字标签、歌曲标题和拼音候选均正常显示。 |
| 真实读取 | API 34 的 `/sdcard/音乐/weiwan-m0/` 使用自生成音频；Service 读到第一首的 26 字节 `.lrc`、JPEG 文件头，UI 展示歌词，系统媒体卡显示封面。MP3 和 FLAC 均进入 Playing。 |
| Activity 销毁与锁屏 | 在 Activity 已销毁的 M0 初测中，实际点击系统媒体卡的“下一首”从 M0 First 切到“你好”。息屏后系统媒体键切到 M0 Second，`headsethook` 暂停于 20,730 ms，再次发送后继续播放。唤醒后点系统媒体卡，重建的 Slint 窗口显示 M0 Second 和“暂停”。 |
| 输入与返回 | API 34 的 Gboard 简体拼音键盘依次敲 nihao，候选栏点“你好”后搜索只剩一条。API 29 的 Fcitx5 0.1.3 也用同样操作从两首筛到“你好，世界”。从“关于”页向内滑动边缘回到歌曲列表。根页返回将任务移到后台，API 34 复测观察到 Launcher 在前台、原 Activity 保留在任务历史，Service 的媒体通知与播放持续。 |
| 系统显示 | API 34 键盘弹出时播放控制位于键盘上方。手势区、状态栏与内容之间有安全区留白。切换系统深色、字体 130% 后，列表、搜索框和按钮随之更新。截图在 `docs/screenshots/m0/android-*.png`。 |
| 辅助技术 | API 34 上 UiAutomation 只读到五个原生容器，未暴露 Slint 播放按钮、搜索框和曲目。该模拟镜像未装 TalkBack；完整读屏属于 P1，届时需要接入可访问性节点或原生桥接，并使用实际 TalkBack 复验。 |

## 万项媒体会话

压力夹具使用三个实际可播放的本地文件，循环组成 10,000 个独立队列项。逻辑 ID 包含队列版本与序号。全量方案将全部项目送入 ExoPlayer 和系统会话。滑窗方案由 Rust 提供以当前项为中心的至多 65 项；当距边缘只剩 8 项时，Service 增量移除远端项并补齐近端项，保留当前 MediaItem、位置与播放状态。这条链路在 Activity 已销毁时照常工作。

API 34 上实际由系统媒体键连续下一首 70 次、上一首 48 次。观察到队列窗口从 `[0,65)` 移至 `[25,90)`，随后反向移回 `[0,65)`，最后停在逻辑序号 22 且仍在播放。选择 65 项滑窗；系统公开的队列覆盖当前邻域，软件内完整队列由 Rust 持有。

2026-12-01，API 34 x86_64 模拟器，WHPX、2048 MiB 虚拟内存，Rust 与 Android 均为 Release 构建。每组 3 次，按全量、滑窗交替从新进程启动，点击同一首 MP3。用单调时钟从 Service 收到播放命令开始计时，由日志取得提交耗时与首次 `isPlaying=true` 的时间，点击后约 6 秒用 `dumpsys meminfo` 取 PSS。下表为各轮原始数值，括号内为中位数。

| 会话模式 | 提交到 ExoPlayer / ms | 首次 Playing / ms | 播放进程 PSS / KiB |
| --- | --- | --- | --- |
| 全量 10,000 项 | 566、641、516（566） | 1092、1271、826（1092） | 120404、116078、114432（116078） |
| 滑窗 65 项 | 31、24、24（24） | 350、280、296（296） | 73685、73257、74447（73685） |

复测时安装测试包，授予文件权限并准备至少一首本地音乐。每个模式从新进程开始。在歌曲列表点第一首，查看 `adb logcat -s WeiwanM0` 的提交耗时与首次收到实际 Playing 事件的耗时，用 `adb shell dumpsys meminfo app.weiwan.player` 读取进程 PSS。

```powershell
adb shell am force-stop app.weiwan.player
adb shell am start -n app.weiwan.player/.PlayerActivity --ei m0.queueSize 10000 --ez m0.fullMirror true
# 下一轮省略 --ez m0.fullMirror true 即为滑动窗口。
```

## M0 审查修订

按钮命令在每次 JNI 调用后弹出 local frame，释放该命令生成的 Java 局部引用。已附着的线程确实可以长期保留局部引用；Android 8.0（API 26）起支持动态增长的引用表。审查所述「点击 512 次即在 API 26 溢出」与 Android 运行时文档有出入。[Android JNI 版本说明](https://developer.android.com/ndk/guides/jni-tips#unsupported-features)

Media3 1.9.2 的默认 usage 已是 MEDIA，默认 content type 是 UNKNOWN。播放器现在显式声明 MUSIC，保留由 ExoPlayer 管理音频焦点的设置。媒体通知属于运行时通知权限的豁免范围，应用移除了 `POST_NOTIFICATIONS` 声明。[Media3 1.9.2 源码](https://github.com/androidx/media/blob/1.9.2/libraries/common/src/main/java/androidx/media3/common/AudioAttributes.java) · [媒体会话通知豁免](https://developer.android.com/develop/ui/compose/notifications/notification-permission#exemptions-media-sessions)

选歌命令携带可见列表的版本。在工作线程准备镜像和播放器线程接受新队列时均核对版本，过期请求保留已有队列。滑窗操作的 JNI 调用和 JSON 转换移到工作线程，应用差量之前再核对镜像对象与当前媒体项。旧 Activity 退出时仅清理自己的唤醒器。常规构建关闭压力探针日志及为探针读取封面头的操作。

Rust 单元测试覆盖空队列、短队列、满窗口、首尾与所有万项索引，并回归连续时间戳及含方括号的歌词。Kotlin 单元测试覆盖窗口向前、向后所有 1–64 项位移，以实际增删索引还原目标队列，同时检查重叠项从未移除。

API 34 审查复测使用一首长 MP3 和一首 3 秒 FLAC。队尾自然结束后点一次播放，系统会话保持同一个队列项，从 0 ms 重新进入 Playing。两段连续时间戳后的“副歌 [Chorus]”完整显示在播放控制上方。130% 系统字号下的按钮和深色界面见 [API 34 截图](../screenshots/m0/android-api34-dark-font130.png)。

异步滑窗复测中，退到后台仍可连续通过系统媒体键前进 70 次、后退 48 次。日志记录到逻辑项 57 时换窗到 `[25,90)`，项 32 时换回 `[0,65)`，最终项 22 继续播放。随后从最近任务划掉应用，系统事件日志确认 Activity 已销毁，媒体键仍能切至项 23。重新打开应用显示相同歌曲、歌词和播放状态。[恢复后的播放界面](../screenshots/m0/android-api34-restored.png)

```powershell
cargo test --locked --manifest-path crates/weiwan-android/Cargo.toml
./apps/android/gradlew.bat -p apps/android testDebugUnitTest -x buildRust
```

## 真机补验

Android 8 / API 26、arm64 手机与厂商后台回收、电池消耗、蓝牙耳机物理键、锁屏 60 分钟和两小时稳定性仍需真机验收。模拟器的 `headsethook` 验证了系统媒体键分发链路。这里的短时息屏记录和模拟器 PSS 作为 M0 可行性依据，真机数据另列。

Slint 的 NativeActivity 接入要求来自[官方 Android 指南](https://docs.slint.dev/latest/docs/slint/guide/platforms/mobile/android/)。前台服务的生命周期依据 [Media3 后台播放文档](https://developer.android.com/media/media3/session/background-playback)。新系统的授权路径依据 [Android 所有文件访问权限说明](https://developer.android.com/training/data-storage/manage-all-files)。
