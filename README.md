<h1 align="center">小浣熊灵动岛 · Raccoon Island</h1>

<p align="center">在桌面上看消息、切歌、计时。双击一下，小浣熊就会探出头来。</p>

<p align="center">
  <img src="docs/preview.webp" width="720" alt="灵动岛从时钟收起为胶囊，双击后小浣熊探头，随后打开工作台、调整背景透明度并预览喝水提醒">
</p>

小浣熊灵动岛是用 Rust 编写的独立桌面应用，支持 Linux X11，并提供 Windows 与 macOS 实验后端。它用 egui 和 OpenGL 绘制窗口与玻璃效果，无需安装 KWin 插件。鼠标移到岛上就能展开面板，移开后自动收起。想让面板多留一会儿，点一下右上角的图钉。

## Windows 与 macOS（实验性）

**下载安装** · [0.2.4 桌面测试版（贡献者 Fork，PR #1 对应版本）](https://github.com/TudouXiang/raccoon-island/releases/tag/v0.2.4-desktop.1)。Windows x64 可选 MSI 安装包或便携 ZIP，macOS Apple Silicon 请选择 `aarch64-apple-darwin.zip`。Windows 安装包未签名，macOS 应用未经公证。未签名 MSIX 仅供开发测试。校验值见同页的 `SHA256SUMS.txt`。仅从源码编译时需要 Rust。

所有展开页面共用 474 × 362 逻辑点的面板。右键悬浮岛打开设置，底部按钮可切换到 Windows 通知区域或 macOS 菜单栏。单击图标开合，右键打开设置，再点「恢复悬浮」。Windows 可能将图标放在隐藏图标区，可手动拖出。

维护者可在 GitHub Actions 的 **Desktop builds → Run workflow** 选择默认分支并勾选「创建桌面测试版发布草稿」。三平台测试及打包成功后，工作流校验附件、生成 SHA-256 清单并创建独立的预发布草稿。请核对签名、版本和附件后手动发布。普通推送和 PR 仅上传构建产物。

进入「设置 → 快捷键」，翻页选择主面板、页面、内置工具或提醒预览，点「点击录制」，按 Ctrl 或 Alt 加字母或数字，可同时按 Shift。macOS 对应 Control / Option。Esc 取消，清除可释放快捷键。默认不注册任何组合键。重复按同一组合键收起，编辑中暂停跳转以保护草稿。热键只在程序运行时生效。

### Windows x64

安装 Visual Studio C++ 构建工具与 Windows SDK 后运行 `cargo build --release --locked`，可直接运行 `target/release/raccoon-island.exe`。生成每用户 MSI 安装包还需 .NET SDK 和 WiX 5。在仓库根目录使用 PowerShell：

```powershell
dotnet tool install --tool-path .\target\wix wix --version 5.0.2
.\packaging\windows\build.ps1 -Wix .\target\wix\wix.exe
```

MSI 在当前用户开始菜单创建快捷方式。更新或卸载前请先从设置退出。配置和记录位于 `%LOCALAPPDATA%\raccoon-island`，卸载保留用户数据。音乐页使用 Windows 系统媒体会话。托盘入口是原生图标，不占用任务栏应用按钮区域。

**接收其他应用的通知**需要安装已签名且受信任的 [MSIX 版](packaging/windows/MSIX.md)，或在开发者模式注册应用清单。普通 MSI 和独立 EXE 不含此包身份。先退出旧版，再从开始菜单启动 MSIX 版，进入「设置 → 通知与电池」，打开「接收其他应用的 Windows 通知」，在系统弹窗中授权。默认关闭，旧版配置不会自动开启。

授权后仅处理运行期间新到达、带有可读文本的 Windows 通知。不会补读通知中心历史，也不会清除系统通知。仅在内存中保留最近 30 条，关闭监听或检测到撤权时清除岛内应用消息。演示保护会隐藏并静默接收，彻底停止读取请关闭监听。应用自绘浮窗、被系统过滤或迅速撤回的通知可能无法显示。

### macOS 12+

安装 Xcode Command Line Tools，执行 `bash packaging/macos/build.sh`。生成的应用压缩包在 target 下，默认匹配本机架构。脚本仅作本地临时签名，未公证。配置位于 `~/Library/Application Support/raccoon-island`。在音乐页主动连接 Music 或 Spotify 后按系统提示授权自动化。

macOS 的公开通知接口仅提供本应用收到的通知，暂不支持读取其他应用通知。两个平台的内置计时和 JSON 提醒均可用。蓝牙电量取决于设备，天气使用系统 curl。剪贴板记录默认关闭。下文的 X11 依赖、桌面服务和 XDG 路径仅适用于 Linux。

## Linux 快速开始

需要 X11 桌面、支持 OpenGL 的显卡驱动和 [Rust 稳定版工具链](https://rustup.rs/)。建议使用最新版 stable，当前没有原生 Wayland 后端。

在 Debian、Deepin 或 UOS 上，可以用以下命令安装构建工具、运行库和中文字体。

```bash
sudo apt install git build-essential pkg-config libdbus-1-dev \
  libx11-6 libx11-xcb1 libxrandr2 libxcursor1 libxi6 libxkbcommon-x11-0 \
  libgl1 libegl1 fontconfig fonts-noto-cjk xdg-utils

git clone https://github.com/Lydia630/raccoon-island.git
cd raccoon-island
cargo build --release --locked
./target/release/raccoon-island
```

启动后看主屏幕顶部。**右键点击灵动岛**即可打开设置，左下角的「退出应用」可以关闭程序。

<details>
<summary>可选 · 添加到当前用户的应用菜单</summary>

在仓库根目录执行以下命令。桌面会话的 `PATH` 需要包含 `~/.local/bin`。

```bash
install -Dm755 target/release/raccoon-island "$HOME/.local/bin/raccoon-island"
install -Dm644 assets/icon.png "$HOME/.local/share/icons/hicolor/128x128/apps/raccoon-island.png"
install -Dm644 raccoon-island.desktop "$HOME/.local/share/applications/raccoon-island.desktop"
```

</details>

## 试试这几种操作

| 想做什么 | 怎么操作 |
| --- | --- |
| 叫出小浣熊 | 双击收起的胶囊，或在「此刻」轻点小浣熊的头。岛会轻轻一抖，小浣熊探头后淡出。 |
| 调整外观 | 右键打开「外观」。可选胶囊或刘海、四款主题、164–322 px 收起宽度和 0–100% 背景透明度。 |
| 听歌看词 | 打开支持 MPRIS 的播放器，在「音乐」切歌或暂停。把带时间戳的 `.lrc` 拖到岛上，点「配词」关联当前曲目。 |
| 开始专注 | 在「专注」选时长并启动。收起后仍能看到倒计时，完成后可在工作台查看最近七天的专注统计。 |
| 留下待办 | 在「消息」里点通知旁的加号，编辑并保存成待办。开启内容隐藏或演示保护时，加号会隐藏。 |
| 暂存文件 | 拖到岛上，在「置物」点击文件名打开。移除条目会保留原文件。也可在这里导入 `.ics` 日程或应用主题 JSON。 |

**透明度只改变背景。** 调到 0% 时底色不透明，数值越大越能看见桌面，文字和图标保持清晰。点滑杆旁的「默认」可恢复当前主题的透明度。如果看到「需桌面合成」，请先打开桌面合成效果。

## 工作台与提醒

点面板右上角的**四格图标**进入工作台，滚轮翻页。点「管理」可停用或重新启用内置工具，点卡片上的图钉可把常用工具移到首位。

- **日程** · 今日一览、日历日程、待办清单、便签本、我的日子、习惯打卡。
- **生活** · 喝水记录、冲泡计时、世界时钟、天气预报、下班倒计时、帮我选。
- **桌面与计时** · 剪贴板、系统监控、蓝牙设备、音量控制、定时提醒、专注统计。

喝水和站立提醒默认每小时各一次。打开 **设置 → 提醒插件**，点间隔文字可切换周期或关闭，点「试一下」可立即预览。喝水提醒还可改为每两小时一次。点喝水提示打开「喝水记录」，再点「喝一杯」记下水量。这里还可以限制提醒时段。

### 添加自己的提醒

打开「提醒插件 → 插件目录」，新建 `eyes.json` 并保存以下内容。灵动岛会自动加载，移走这个文件就能卸下提醒。

```json
{
  "id": "eyes",
  "name": "远眺提醒",
  "title": "看看远处吧",
  "message": "放下手里的事，让眼睛休息 20 秒。",
  "minutes": [20, 40],
  "enabledByDefault": true,
  "icon": "eye"
}
```

这个例子默认每 20 分钟提醒一次，点击间隔可切换到 40 分钟，再点一次关闭。`id` 必须唯一，可用 1–64 个英文字母、数字、下划线或连字符。`minutes` 不能为空，每个值都要是 1–1440 之间的整数。每个文件限 16 KiB。

提醒插件只读取 JSON 数据，不执行脚本。工作台工具则使用 Rust 实现，开发时可从[工具注册表](src/tools/mod.rs)和[提醒加载逻辑](src/preferences.rs)读起。

## 桌面集成与隐私

- **Linux 通知**默认开启，通过会话 D-Bus 监听标准桌面通知，系统原有通知仍会显示。岛内仅在内存保留最近 30 条消息，退出后清空。若收不到通知，先到「设置 → 通知与电池」检查监听状态，部分桌面会限制 D-Bus 监听权限。
- **屏幕共享**前可在「设置 → 交互与特效」开启「演示保护」。灵动岛会静默接收并隐藏应用消息，系统自己的弹窗仍需在桌面设置中关闭。要停止接收并清除岛内应用通知，请关闭「接收应用通知」。
- **剪贴板**默认关闭。开启后最多保留 30 条文本，停用或退出即清空记录。开关状态会保存，复制敏感信息前建议暂停记录。
- **电池、蓝牙和音量**分别依赖 UPower、BlueZ 和 WirePlumber 的 `wpctl`。电池放电时，低电量提醒分为 20% 和 10% 两档。
- **天气**需要 `curl` 和 CA 证书。选择城市后，应用会向 [Open-Meteo](https://open-meteo.com/) 查询城市名和对应坐标的预报。打开天气页时可能自动刷新，不会自动定位。

配置默认保存在 `~/.config/raccoon-island/`。如果 `XDG_CONFIG_HOME` 是绝对路径，应用会改用该目录下的 `raccoon-island/`。

| 文件 | 内容 |
| --- | --- |
| `settings.json` | 外观、交互、通知开关和提醒间隔 |
| `workbench.json` | 工具排序、日程、待办、便签、饮水与专注记录等，保存在本地明文文件中 |
| `plugins/*.json` | 周期提醒定义。首次创建插件目录时写入[喝水](plugins/water.json)和[站立](plugins/stand.json)两个示例 |

## 致谢

交互设计参考了[小唐岛仔](https://github.com/Renly1994/xiaotang-daozai)。农历、会议链接处理与时区城市数据的来源及许可见 [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES)。
