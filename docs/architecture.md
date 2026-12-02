# 未完模块架构

```text
Windows   Slint、托盘、SMTC → 桌面控制器 → Rust 队列 → 解码线程 → WASAPI
                                ├→ SQLite 音乐库、歌单、收藏和播放快照
                                └→ 扫描线程 → 标签、歌词、封面 → SQLite
Android   Slint / NativeActivity → Rust 曲库、浏览和队列 → SQLite
                     └→ MediaController → MediaSessionService → ExoPlayer → 系统音频输出
                                             └→ JNI → 当前项、位置、播放记录
Gallery   UI 夹具 → 共享组件与布局 → 离屏截图 / 万首曲库渲染测量
```

| 模块 | 职责 |
| --- | --- |
| `crates/weiwan-library` | 递归读取指定目录，按内容探测容器，读取标签和时长，匹配同目录歌词与封面。扫描跳过目录链接，内嵌图片只在请求缩略图时读取。 |
| `crates/weiwan-domain` | 每个队列项有独立 UUID，维护播放顺序、原始顺序、插播、随机和循环。 |
| `crates/weiwan-persistence` | 两端共用 SQLite 曲库、浏览和排序、歌单交换、JSON 备份与封面缓存。按大小和修改时间复用标签，可注入平台解码能力探测。 |
| `crates/weiwan-playback` | Windows 解码、重采样、输出端点监听和播放状态。音频回调从有界环形缓冲取样。 |
| `apps/windows` | `Weiwan.exe` 入口，连接实际曲库、Slint 模型与播放引擎。默认音乐根为 `E:\音乐`。 |
| `ui/shared`、`ui/desktop`、`ui/mobile` | 两端共用颜色、字体、间距及基础控件，桌面和手机分别布局。 |
| `crates/weiwan-android`、`apps/android` | Gradle 打包 Rust 动态库。Activity 负责呈现与权限交互，服务拥有播放器与系统媒体会话。 |
| `apps/ui-gallery`、`tests/fixtures/ui` | 独立的可重复渲染和压测入口，使用夹具控制尺寸、数据与主题。 |

Android 的 `Application` 建立应用私有数据库和进程级播放状态，Activity 重建时重新连接。Rust 后台线程读取标签、提交扫描批次和保存队列。Media3 从逻辑队列取至多 65 个相邻项，处理音频焦点、输出变化和系统媒体命令。界面隐藏时停止 Slint 进度与歌词更新，播放服务继续输出。存储权限与设备兼容记录见 [Android M2](decisions/android-m2.md)。

Windows 窗口从 SQLite 的独立读取连接加载曲目。扫描在线程中分批提交，控制器按曲目 UUID 保留引用。队列命令由 Rust 域模型计算，SMTC、托盘和 Slint 共用同一组播放动作。对已启用预解码的格式，工作线程在同一输出环形缓冲中衔接下一项，回报实际消费到的队列项。Gallery 使用固定夹具。
