# 未完 M0 模块

```text
Windows     Slint 窗口 ── 后台扫描 ─────────────┐
                    └── 播放命令 → 音频工作线程 │
                                → WASAPI     ├→ weiwan-library → 本地音频、歌词和封面
Android     Slint / NativeActivity ── JNI ────┘
                    └── MediaController → MediaSessionService → ExoPlayer
                                               └── 回报进程内 Rust 状态
Gallery     JSON 夹具 → 共享组件与桌面布局 → PNG / 万项列表测量
```

| 模块 | M0 职责 |
| --- | --- |
| `crates/weiwan-library` | 递归读取指定目录，按内容探测容器，读取标签和时长，匹配同目录歌词与封面。扫描跳过目录链接，内嵌图片只在请求缩略图时读取。 |
| `crates/weiwan-playback` | Windows 解码、重采样、输出端点监听和播放状态。音频回调从有界环形缓冲取样。 |
| `apps/windows` | `Weiwan.exe` 入口，连接实际曲库、Slint 模型与播放引擎。默认音乐根为 `E:\音乐`。 |
| `ui/shared`、`ui/desktop`、`ui/mobile` | 两端共用颜色、字体、间距及基础控件，桌面和手机分别布局。 |
| `crates/weiwan-android`、`apps/android` | Gradle 打包 Rust 动态库。Activity 负责呈现与权限交互，服务拥有播放器与系统媒体会话。 |
| `apps/ui-gallery`、`tests/fixtures/ui` | 独立的可重复渲染和压测入口，使用夹具控制尺寸、数据与主题。 |

Windows 样例读取用户曲库；Gallery 生成的歌曲仅用于界面验证。M1 引入 SQLite 持久化和完整队列编辑时，播放引擎和服务仍通过命令和状态交互。
