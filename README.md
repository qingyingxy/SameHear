# SameHear

在微信、QQ、Discord 或 Oopz 通话里，一边聊天，一边把正在听的音乐放给朋友听。只需在放歌的 Windows 电脑上设置，朋友照常接听，无需安装软件或打开链接。

**Windows 11 x64 · Beta 11**　[下载安装包（MSI）](https://github.com/qingyingxy/SameHear/releases/download/v1.0.0-beta.11/SameHear-1.0.0-beta.11-x64.msi)　·　[下载便携版（ZIP）](https://github.com/qingyingxy/SameHear/releases/download/v1.0.0-beta.11/SameHear-1.0.0-beta.11-x64-portable.zip)　·　[版本说明](https://github.com/qingyingxy/SameHear/releases/tag/v1.0.0-beta.11)　·　[SHA-256](docs/Beta11-SHA256SUMS.txt)

<img src="docs/beta11-duet.png" width="300" alt="同时分享音乐和麦克风，点停止分享音乐可继续聊天"> <img src="docs/beta11-changed.png" width="300" alt="接入程序发生变化时暂停，等待手动恢复">

*截图使用模拟设备。左图正在分享，右图检测到接入程序变化后已关麦。*

## 第一次使用

1. **安装或解压**　通常选 MSI。使用便携版时请完整解压，再打开 `SameHear.exe`。应用依赖系统 WebView2。此测试版尚未进行代码签名，Windows 可能提示未知发布者。
2. **配置通话分享**　首页会检查虚拟麦克风。缺少 VB-CABLE 时，点「配置通话分享」可以从 [VB-Audio 官网](https://vb-audio.com/Cable/) 下载驱动。驱动需管理员授权，安装后按提示重启，核对 Windows 默认输入和输出。只想在本机试用可以跳过这一步。
3. **选择通话输入**　在通话软件中将麦克风设为 SameHear 提示的设备，通常是 **CABLE Output**。扬声器仍选自己的耳机。
4. **放歌**　播放音乐，点两只猫下方的应用名选择播放器，再点「开始分享」。想一起聊天时打开「麦克风」。点「停止分享音乐」可以继续说话，通话结束后点「全部停止」。

[首次配置图解](docs/首次通话分享.png) · [设备与安装说明](docs/轻量通话安装.md) · [使用说明](docs/使用说明.txt) · [通话测试](docs/通话测试.txt)

## 分享时可以做什么

- **选择声音**　可以选择一个播放器、混合多个应用，或分享整个播放设备。整机分享也会包含通知和通话声音，建议优先选播放器。
- **随时调节**　两张唱片分别控制分享声和人声，外环显示本机电平。说话时可以自动降低背景音乐。把人声音量调到零后麦克风仍在采集，关麦请点开关。
- **手动接入保护**　检测到原录音会话离开、切换或新增会话时，暂停两路采集。即使在托盘中也会生效，核对当前程序后再手动恢复。
- **先试听**　打开「设置 → 测试 → 本机混音试听」，用耳机听 5 秒混音，不需要拨号。也可以用「模拟通话」熟悉按钮。

> 虚拟线可以被其他程序共同使用。试麦也可能接入，通话软件若保持同一录音会话，挂断或换人可能无法检测。状态和波形只反映本机情况。微信等软件的降噪、回声消除及网络状况仍可能让音乐断续。

[Beta 11 更新与验证](docs/Beta11-更新与验证.md) · [历次更新与功能清单](docs/1.0-功能清单.md) · [按软件调整音乐](docs/Beta5-更新与验证.md) · [开发流程](CONTRIBUTING.md)

## 不开麦，先模拟一次通话

1. 打开 SameHear，初次使用时可以选择 **先在本机试用**。
2. 点 **设置 → 测试 → 模拟通话**，再点 **模拟接通 → 开始分享**。点 **停止分享音乐** 可以看到人声继续。点 **模拟挂断** 后重新接通，音乐不会恢复。演练只用了合成信号，听不到声音是正常的。点 **结束演练** 回到首页。
3. 点 **设置 → 测试 → 15 秒自测**。拖动音乐和人声滑块，观察两张唱片的外环和猫咪耳机线的变化。自测在内存中运行，全程无声。结束后恢复原音量。
4. 在 **设置 → 设备 → 使用方式** 选「本机检测 · 不发送」，再点 **测试 → 通话音频检测 → 开始模拟检测**。程序会测试仅音乐、仅人声、两路同时出现和人声停止后音乐继续四个阶段。参见[检测方法与实测边界](docs/quality-check.md)。
5. 想使用自己的播放器，先选 **先在本机试用**，播放音乐后选中它，保持麦克风关闭，点 **开始检测**。耳机里仍是播放器原声。首次连接可能需要几秒，期间可停止。

<img src="docs/beta5-preferences.png" width="300" alt="偏好和分享快捷键"> <img src="docs/beta5-tools.png" width="300" alt="无声模拟通话与诊断">

## 哪些声音会被读取

| 操作 | 行为 |
| --- | --- |
| 打开或刷新 | 读取可用设备和应用音频会话信息。不会启动采集、恢复开麦或自动开始分享 |
| 配置通话分享 | 读取设备列表及必要的驱动注册状态。安装按钮只在确定缺少组件并且音频已停止时出现。不会自动开始通话或开麦 |
| 模拟通话 | 可接通、挂断、关人声、加音乐、模拟第二个程序接入。演练音量不会覆盖日常设置 |
| 本机试麦 | 点「开麦试 12 秒」后才打开选中的真实麦克风，和模拟音乐在内存中混合，到时关麦。不播放、不写入虚拟线 |
| 分享前接入提示 | 配好虚拟线后，在空闲的首页低频查询选定输入的录音会话。只读元数据，不启动录音或发送。提示多个录音会话、未知程序和失效的设备配对 |
| 本机混音试听 | 只采集指定来源和本次确认的麦克风，回放前释放输入。音量设置与首页同步，回放只用原选定的本机设备 |
| 手动接入保护 | 接入改变后释放人声和分享来源，清空旧音频。只剩一个稳定会话后可在主界面确认恢复。多会话期间只能等待或全部停止 |
| 按需开麦 | 仅在明确授权后观察选定虚拟麦克风的录音会话。程序单独占用输入时可能开麦，试麦也可能触发 |
| 15 秒自测 | 仅合成两路测试信号。自动结束时，若两路信号曾在同一音频块中产生非零混音，则显示本机自测通过 |
| 模拟检测 | 生成测试音，经过混音、模拟传输和分析。无需硬件，无声，不访问真实麦克风 |
| 单个应用 | 获取指定进程及其子进程。独立播放器优先显示。点击主按钮或主动按快捷键后开始 |
| 分享快捷键 | 默认关闭。只能启动一个活跃的已识别播放器，或在已模拟接通时加入合成音乐。可停止任一来源，不开麦。手动分享需等首个单独接入的会话稳定才送声，快捷键不能恢复暂停的分享 |
| 多选应用 | 核对并确认 1 到 12 个应用。可实时调节各路音量和静音。某个应用退出后，其余应用继续 |
| 系统声音 · 整个播放设备 | 每次单独确认，读取选定耳机或扬声器的整路混音。包含通知、新打开的软件和网页。断开后不会跟随系统默认设备 |
| 停止检测或停止分享 | 停止分享来源并清空这一路的缓冲，保留麦克风原状态 |
| 关闭我的麦克风 | 释放麦克风，保留应用采集。将音量拉到零只会静音 |
| 全部停止 | 关闭两路采集、虚拟输出及待机，结束本次开麦授权 |

**优先使用独立播放器。** 单选浏览器可能包含其他标签页。多选应用排除已识别的浏览器和常见通话程序。进程树里的其他声音也会进入混音。受保护内容、特殊播放路径和部分多进程程序可能无信号。

**使用整个播放设备时，请让通话对方的声音从另一台设备播放。** 只有选定播放设备上的声音会加入。程序会尝试识别常见通话或混音程序，检测到风险或检查中断时停止这一路。网页、改名客户端和游戏内语音可能漏检，通知声也可能触发误停。此功能没有声学回声消除能力。如果只有一副耳机，请选单个应用或多选应用。

音频只在本机内存里处理，试听片段不写入文件、不上传。界面仅接收状态与电平。WebView2 本地存储记住音量、分软件音乐方案、音乐处理和快捷键开关、上次连接的应用名、麦克风及输出偏好。每次启动仍需手动操作。点击官网链接会调用默认浏览器。选择下载时直接连接 VB-Audio，下载过程不上传录音、应用列表或设备标识。

## 用一条虚拟线接入通话

在「设置 → 设备」中选中真实麦克风，「使用方式」选「通话分享」。SameHear 将人声和选中的应用声音送入 `CABLE Input`。微信、QQ 或 Discord 选择对应的 `CABLE Output` 作为麦克风，扬声器仍用耳机。SameHear 不主动改动系统默认设备。

- **手动分享** 可以提前开麦或选歌。首次只有一个稳定的录音会话时开始送声，含未识别的程序。手动开麦会启动本机采集。接入变化后要在主界面核对并恢复，之前开着麦时按钮会写明「恢复并开麦」或「恢复麦克风」。
- **声音状态** 区分「正在分享」「仅分享音乐」「仅系统声音」「仅发送人声」和「当前静音」。它取决于开关、音量和各应用的静音设置。把人声音量拉到零仍会采集，关麦请用开关。
- **按需开麦** 在点「本次允许」后生效。检测到匹配微信、QQ、Discord 或 Oopz 的单一活动录音会话时，按开关状态转发人声。音乐始终需要手动分享。
- **按需模式的挂断和重拨** 以虚拟麦克风的占用情况为准。会话归零后释放两路声音并等待下次接入。手动关掉的人声保持关闭。多个会话、无法识别或直接更换接收方时暂停，需要先让整条线空闲。
- **后台运行** 可用右上角按钮收起到托盘。按需模式和演练期间关窗口也会收起。左键点击图标或再次启动可恢复窗口。右键可以停止分享、关麦、全部停止或退出。没有开机启动项或常驻服务。

**试麦、静音、挂断后仍占用输入都可能让人声继续转发。** 判断依靠进程名和 Windows 音频会话，同一虚拟线上的其他程序也可能收到声音。要明确结束授权，请点「全部停止」。完全退出会停止送声，若还要继续通话，请先切回真实麦克风。

## 原麦克风扩展实验与其他参考

**原麦克风扩展已生成独立 Windows x64 DLL。** 通过[自检包生成脚本](scripts/apo_package.py)可在本机生成离线测试包。Windows 已在独立程序内创建扩展并验证跨进程混音。测试使用合成声音，未安装到系统麦克风。设备标识可以核对，实际微信接收范围和远端听感仍未验证。[查看扩展验证记录](docs/apo-extension.md)。

[原麦克风扩展的离线实验](docs/apo-lab.md)已能模拟停止伴奏后继续说话。对比[模拟通话](docs/SameHear-apo-call.wav)和[同时进行的普通录音](docs/SameHear-apo-recording.wav)，留意第 5 秒。两段均为合成音频。

[接收范围和音效兼容性检查](docs/apo-receivers.md)记录了较早的一次微信通话。默认通信输入上出现了一个文件名匹配微信的活动录音会话，挂断后活动会话归零。还不能把它对应到实际音效实例。第二条通话加入时停止音乐只在模拟环境中验证。那次检查没有向微信发送音乐。原麦克风扩展尚未安装，桌面版仍使用虚拟线。

[Windows 通话混音技术调研](docs/windows-call-routes.md)比较了现成声卡、原麦克风扩展和虚拟麦克风，并记录了本机只读检查结果。

想知道朋友实际听到了什么，可以用[手机接听的 60 秒检查步骤](docs/call-check.md)和[中文报数配乐样本](docs/SameHear-call-60s.wav)。第一轮可保持电脑真实麦克风关闭，重点比较人声前后两段相同的音乐。接入真实通话仍需匹配的虚拟线。

驱动安装后，Windows 可能自动把普通播放和录音切到虚拟线。先确认系统默认输出仍是自己的扬声器或耳机，默认输入仍是真实麦克风。SameHear 只提示，不自动切换。先结束使用该线的通话及录制，再点「发送测试音」。占用检查有延迟，中途接入的软件仍可能收到部分测试音。

分享音量忽大忽小时，试试设置里的「自动平衡分享音量」。首次默认关闭，沿用旧版增强开关的选择。它会对整条分享音轨最多提升或降低 12 dB，之后再应用手动音量。麦克风输入增益保持独立，合并后仍有峰值保护。它无法补回缺失的音频或控制通话软件的降噪。[按进程采集实测记录](docs/wasapi-check.md) · [按需开麦与托盘](docs/standby.md)

## 从源码运行

[本地开发、版本发布和恢复流程](CONTRIBUTING.md) · 日常验证用 `npm.cmd run check`，界面改动用 `npm.cmd run check:all`。Git 保存源码、文档、锁文件和合成试听素材。构建产物保存在本地 `artifacts/`。对外发布的安装包和便携包放在 [GitHub Releases](https://github.com/qingyingxy/SameHear/releases)。

本机已验证 Rust 1.98.1 的 Windows GNU x64 工具链、Node.js 24.13、npm 11 与 WebView2。首次安装依赖需要联网。在项目根目录使用 PowerShell。

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
npm.cmd ci
npm.cmd run desktop
```

单独启动 Vite 只能看到界面。原生音频依赖 Tauri。开发时需让 npm 能在当前环境中执行，端口 1420 空闲。

### 构建和打包

```powershell
npm.cmd run build
cargo build --locked --release --workspace --features custom-protocol
python scripts/portable.py
python scripts/installer.py
```

直接运行 `python scripts/portable.py` 会构建网页和桌面程序，在 `artifacts` 下生成文件夹、标准包以及带合成样本的通话测试包。两个 ZIP 都会逐文件比对并附带 SHA-256 校验文件。需要安装版时，接着用 Windows x64 Python 3.11 运行 `python scripts/installer.py`。脚本使用标准库 msilib 和 Windows Installer 生成带内置 CAB 的 MSI 与 SHA-256。已缓存依赖时可设置 `$env:CARGO_NET_OFFLINE = "true"`。

### 验证

Windows x64 环境使用 Python 3.11。运行 `npm.cmd run check:ui` 可单独构建和检查模拟界面。已有两个 ZIP 和 MSI 时，用 `npm.cmd run check:release` 核对版本及发布文件，不会重打包或安装。分步排查时可按需运行下面的命令。

```powershell
npm.cmd test
python -B tests/test_apo_baseline.py
cargo fmt --all --check
cargo test --locked --workspace --features custom-protocol
cargo test --locked -p samehear-audio --release --example ducking --example call_music --example music_modes
cargo clippy --locked --workspace --all-targets --features custom-protocol -- -D warnings
.\target\release\samehear-check.exe --self-test
.\target\release\samehear-check.exe --simulate
```

界面和编解码检查需要 Python Playwright 和本机 Edge，快捷键检查还使用 psutil。11 套界面脚本使用模拟设备。桌面测试在临时配置中运行，验证实际窗口、托盘和改键，迁移测试还会启动旧版程序。以下命令不打开真实麦克风。截图在 `target/screens`。安装包检查默认只读取 MSI，额外传入 `--local-install` 才会用独立随机标识在当前用户下安装、升级和卸载测试副本。

```powershell
python tests/station_ui.py
python tests/meter_ui.py
python tests/duo_ui.py
python tests/player_ui.py
python tests/audition_ui.py
python tests/sound_ui.py
python tests/guard_ui.py
python tests/route_ui.py
python tests/beta_ui.py
python tests/cable_setup_ui.py
python tests/cable_hint_ui.py
python tests/desktop_smoke.py --shortcut
python tests/upgrade_profile.py
python tests/codec_check.py
python tests/installer_check.py
python scripts/listen.py
python tests/listen_ui.py
```

`scripts/listen.py` 将新旧版合成素材整合成一个离线试听页。`tests/listen_ui.py` 使用无声输出测试同步切换、进度和循环。额外的长测用内存里的合成信号执行四小时音频的加速模拟。资源对比需要本机同时保留上一版和当前版的便携目录，测试时退出旧实例。脚本为每轮程序创建临时配置，不使用调试端口。

```powershell
cargo run --locked --release -p samehear-audio --example mix_cost
cargo test --locked --release -p samehear-audio --test stability long_mix_reset -- --ignored --nocapture
python tests/player_bench.py --compare --rounds 2 --seconds 12
python tests/player_bench.py --compare --idle-only --seconds 45
python scripts/quickstart.py
```

可选的两项只读检查会验证本机已有虚拟线，并从官网获取标准包，核验哈希、文件锁、数字签名与清理。两项均不启动驱动安装器。在已安装的机器上，可另用桌面测试核对配置窗口。若已留有 Pack46 官方原始 ZIP，可将其路径赋给环境变量 `SAMEHEAR_TEST_CABLE_ZIP` 进行离线验证。

```powershell
cargo test --locked -p samehear --release --features custom-protocol cable_setup -- --ignored --nocapture --test-threads=1
python tests/desktop_smoke.py --existing-cable
```

可选运行 `python tests/audition_desktop.py`，验证真实窗口中的 5 秒采集、回放和取消。脚本通过 Cargo 离线构建测试子进程，只采集这个进程的静音，在核对过的物理播放设备回放零值。退出其他 SameHear 实例后运行。不会打开真实麦克风或写入虚拟线。用 `python tests/audition_desktop.py --profile` 还可验证自定义 Discord 方案，无需启动 Discord。加上 `--expiry` 可在本机模式等待 60 秒，检查未播放片段自动清除。

以下两项额外检查会向默认播放设备写入极低电平的测试信号，只按进程标识采集测试工具创建的子进程，保持真实麦克风关闭。需要普通交互式 Windows 桌面及可用的播放设备。受限环境可能拒绝读取会话列表。

```powershell
.\target\release\samehear-check.exe --loopback
python tests/desktop_smoke.py --loopback --exe artifacts/SameHear-v1.0.0-beta.11-win-x64/SameHear.exe
```

### 源码入口

- [按软件调整](src/MusicPreferences.vue)通过[会话识别](crates/samehear-audio/src/platform/tuning.rs)选择[音乐方案](crates/samehear-audio/src/sound.rs)。[音乐处理](crates/samehear-audio/src/call_music.rs)和[说话避让](crates/samehear-audio/src/ducking.rs)只调整分享一路。
- [本机试听](crates/samehear-audio/src/platform/audition.rs) 在原生音频线程内保留 240,000 个立体声帧。[试听界面](src/Audition.vue)只接收进度和电平，按本次编号控制播放与清除。
- [通话组件安装](src-tauri/src/cable_setup.rs) 在启动厂商安装器前再次检查本机状态。[获取官方包](src-tauri/src/cable_setup/download.rs)和[解包、签名校验](src-tauri/src/cable_setup/pack.rs)只接受已核对的标准版 Pack46。[首次配置](src/Setup.vue)在缺少组件时显示安装入口。
- [通话控制](crates/samehear-audio/src/platform/call.rs) 按[录音会话状态](crates/samehear-audio/src/platform/standby.rs)连接和释放两路声音。[托盘](src-tauri/src/tray.rs)复用同一个控制器，只允许停止和显示窗口。
- [音频引擎](crates/samehear-audio/src/platform/mod.rs) 管理 WASAPI、会话和停止逻辑。[应用采集线程](crates/samehear-audio/src/platform/application.rs) 让繁忙的 Windows 音频初始化与主混音器分开。单应用和[多应用](crates/samehear-audio/src/platform/group.rs)只使用指定的进程树。
- [播放设备回环](crates/samehear-audio/src/platform/playback.rs) 仅在确认后启动，附带独立的会话检测。[虚拟声卡检测](crates/samehear-audio/src/quality.rs) 分析本地合成信号。
- [混音器](crates/samehear-audio/src/mixer.rs) 以 48 kHz 双声道浮点处理两路声音，独立缓冲、微调时钟偏差、补静音并限制输出峰值。
- [自动平衡](crates/samehear-audio/src/balance.rs) 在手动音量之前估计分享声音的响度。[生成试听](crates/samehear-audio/examples/balance.rs) 使用同一套混音器，运行 `cargo run --locked --release -p samehear-audio --example balance` 可以重新生成对照文件。
- [桌面命令](src-tauri/src/main.rs) 连接 Rust 和 [Vue 界面](src/App.vue)。[控制逻辑](src/useAudio.ts) 负责状态更新、设备选择和音量偏好。
