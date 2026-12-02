# M1 Windows 实现决策

## 音乐库和用户数据

Windows 首次建库时加入 `E:\音乐`。扫描器按目录枚举音频、歌词和封面，复用大小和修改时间一致的原始标签，每 500 首或 1 秒提交一次。文件观察器收到变更后去抖重扫。读取失败的子树保留上次记录，整根失效会标记不可用。移除根目录、排除子目录或文件消失后，歌单和收藏继续引用原来的 UUID。

SQLite 同时保存文件原值和用户修正。重新定位到已扫描的新路径时，事务合并两个记录的歌单引用、收藏、播放事件、修正和队列引用。根目录以外单独定位的文件按单文件复查。未识别的旧库先生成 SQLite 备份，高版本库提示用新版打开。JSON 合并保留本机冲突值，替换导入前备份本机数据。歌单也可通过 UTF-8 M3U8 交换。

数据库版本 2 在 Windows 按路径组件匹配大小写，另存文件的实际拼写。首次从版本 1 升级时先备份数据库，再合并指向同一文件的旧记录和用户引用。自选封面按内容保存在便携目录的 `data/user-covers/`，已有且可读取的旧封面随升级迁入。JSON 备份包含这些图片，清理缩略图缓存只影响可重新生成的图片。

## 播放和桌面集成

队列中的每一次出现都有独立 ID。原始顺序与实际播放顺序分别保存，关闭随机可恢复原顺序。播放状态来自音频线程。恢复上次队列时，窗口显示保存的位置，用户按下播放后打开音频。满足时长阈值或播完时写入一次最近播放记录。

单声道和立体声沿用原解码路径。多声道音源按 Symphonia 的声道掩码混成立体声。中置与环绕采用约 −3 dB 的系数，左右声道共用防削波增益，LFE 不参与混音。重采样和混音均在音频回调外执行。

相邻曲目均为可读的 WAV / FLAC 且各至少一秒时，单个后台线程预读下一项，连续操作时只保留最新的待办请求。解码线程将下一项接到同一 WASAPI 环形缓冲中，按实际输出的完整音频帧切换当前队列项，缓冲欠载时整帧补静音。队列编辑、手动切歌和定位会更新预读目标。MP3、AAC、ALAC、Vorbis 走常规自动切歌。Windows 的 Opus 与 HE-AAC 兼容情况沿用格式矩阵。[Windows 音频格式矩阵](windows-audio-m0.md)

Slint 创建原生窗口后注册 Win32 窗口消息、单实例通知和 SMTC。托盘菜单、系统播放按钮和界面共用控制器。切换到“关闭时退出”会移除托盘图标。截图使用 Slint 离屏后端，完整应用的系统验收使用独立 Win32 桌面。另用隐藏且不可激活的窗口检查系统媒体会话代理回调。[Slint 窗口 API](https://docs.slint.dev/latest/docs/rust/slint/winit_030/trait.WinitWindowAccessor.html) · [Windows SMTC 互操作](https://learn.microsoft.com/en-us/windows/win32/api/systemmediatransportcontrolsinterop/nn-systemmediatransportcontrolsinterop-isystemmediatransportcontrolsinterop)

## 依赖与分发

| 组件 | 用途 | 许可 |
| --- | --- | --- |
| rusqlite 0.37、内置 SQLite | WAL、事务、备份 | MIT、SQLite 公有领域 |
| notify 8.2 | 音乐文件夹变更事件 | CC0-1.0 |
| tray-icon 0.25、souvlaki 0.9 | 系统托盘、SMTC | MIT 或 Apache-2.0、MIT |
| rfd 0.16、arboard 3.7 | 原生文件选择和错误详情复制 | MIT、MIT 或 Apache-2.0 |
| encoding_rs、chardetng、caseless、unicode-normalization | 旧标签修复、Unicode 搜索与分组 | 按锁定版本的上游许可随包分发 |

便携包包含 `Weiwan.exe`、VC 工具链的 x64 可分发运行库 `vcruntime140.dll`、`weiwan.portable`、中文运行说明、MIT 许可、Lucide 声明及依赖许可目录。许可清单从当前 Cargo 解析结果生成，提供每个版本的源码地址。Slint 使用 Royalty-Free 2.0，关于页保留官方 AboutSlint 组件。[M0 平台与许可决策](m0-architecture.md)
