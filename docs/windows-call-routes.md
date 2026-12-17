# SameHear 如何把音乐加进正在进行的通话

[原麦克风扩展的后续进展](apo-extension.md)包括可运行的 Rust DLL、Windows SDK 独立加载和两台输入设备标识的模拟对照。本页保留最初的路线调研。

2026 年 12 月 15 日 · Windows 11 桌面端 · [项目说明](../README.md) · [60 秒听感测试](call-check.md)

**建议把目标定为「首次配置，以后选播放器、点分享」**。用户继续戴原来的耳机，朋友用原来的通话软件。先复用已配置、能隔离来源的音频通路。没有合适通路时，优先研究给原麦克风加一个可卸载的音频扩展。只有扩展不适用，或需要把通话和别的录音分开时，才建议选择独立虚拟麦克风。

这次只读核对了本机设备、音效、微软文档、厂商说明和开源代码。**没有安装或启用任何组件，没有打开麦克风、播放测试音、采集用户音频、发起通话或修改默认设备。** 下文的候选方案均未加入 v0.2.0。当前程序可用于通话的输出仍限于匹配的 VB-CABLE。

## 1. 为什么 Windows 能混音，通话里却不一定能听见

假设用户正在用 EarPods 接微信语音，同时听网易云音乐。这里有三个独立问题。

| 问题 | Windows 的能力 | 对 SameHear 的影响 |
| --- | --- | --- |
| 怎样只取播放器 | [应用回环采集](https://learn.microsoft.com/en-us/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/)能取指定进程及其子进程的声音，也能按进程树排除 | 沿用已有的 [Rust 采集](../crates/samehear-audio/src/platform/application.rs)。分享一个播放器时，播放器仍在原耳机播放 |
| 怎样把音乐和人声相加 | [AudioGraph](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/audio-graphs) 的子混音节点可以合并多路音频，输出到播放设备、文件或程序。现有 [Rust 混音器](../crates/samehear-audio/src/mixer.rs) 也能处理两路增益、漂移和峰值 | 继续使用 Rust。换一个本地混音库解决不了通话输入选择问题 |
| 微信从哪里读到这份混音 | 常规 [WASAPI 接口](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-getservice)区分播放和录音。对录音端点请求写入播放数据的接口会遇到端点类型错误 | 需要接收方提供音频入口、声卡已有的混音录音端、麦克风扩展或虚拟麦克风 |

**公开接口的边界**　在此次查阅的 Windows 与客户端文档里，没有找到一个普通桌面进程可以零安装、零配置、把任意音频写进微信、QQ、Discord 已经打开的物理麦克风的通用接口。这个结论限定于现有第三方桌面通话。自己控制语音会话时有更多选择。

## 2. 按用户需要做多少设置排序

| 通路 | 首次使用 | 保留通话里的原麦克风 | 对「边说边分享指定播放器」的判断 |
| --- | --- | --- | --- |
| 客户端原生接口 | 客户端授权或使用内置分享 | 可以，取决于客户端 | 优先检查。普通个人通话中尚未核实到三家共用的外部实时音频入口 |
| 已有声卡的独立回环混音、已配置的虚拟调音台 | 复用现成混音，必要时在通话里选一次输入 | 仅当通话已选中对应混音输入 | 能排除通话回放和其他软件才推荐。不能仅凭设备名称判断 |
| 已启用的麦克风处理插件 | 验证插件接口、设备关联和现有配置是否允许叠加 | 有可能 | 针对已有用户实验，不要求普通用户安装一套调音工具 |
| Realtek 立体声混音 | 启用现有设备、分流播放、通话改选输入 | 否 | 适合测客户端对音乐的处理。通常录到一路播放混音，真实人声也需另行合入 |
| SameHear 麦克风扩展（APO） | 对兼容设备一次授权安装系统音频组件，可能短暂中断音频 | 有望保留 | 主攻方向。先测试能否保留现有效果、限制接收范围并在退出时恢复正常 |
| 独立虚拟麦克风 | 已有就复用，否则一次安装并在通话中选择 | 否 | 兼容方案。只把混音送给选择该设备的程序，分离录音与聊天更直观 |

### 值得利用的现成入口

- **支持独立混音的声卡**。以 [Focusrite 的自定义回环混音](https://support.focusrite.com/hc/en-gb/articles/360016392940-How-to-create-a-Custom-Loopback-Mix-in-Focusrite-Control)为例，人声和音乐可以进回环总线，朋友的声音只去耳机。普通 Windows 应用可能仍需显示并选中另一个录音输入。已有 [Voicemeeter Remote API](https://download.vb-audio.com/Download_CABLE/VoicemeeterRemoteAPI.pdf) 也提供音频回调，适合已配置好空闲总线的用户。SameHear 不应覆盖原混音台配置。
- **已有 Equalizer APO**。其[配置参考](https://sourceforge.net/p/equalizerapo/wiki/Configuration%20reference/)支持对录音阶段做处理，[设备配置](https://sourceforge.net/p/equalizerapo/wiki/Documentation/)需要按设备检查。即使已安装，也还要有能接收 SameHear 实时声音的处理组件，并验证停止、静音和其他录音程序的行为。
- **客户端合作**。[Discord 的本地 RPC](https://docs.discord.com/developers/topics/rpc)描述了输入设备、音量和降噪等设置，访问受授权及审批限制。可研究减少选设备的步骤，但未在这些设置中找到外部实时音频写入口。[腾讯云 TRTC](https://cloud.tencent.com/document/product/647/74692) 能把程序采集的声音交给自己接入 SDK 的语音会话。未查到个人版微信或 QQ 对已进行的通话开放同等入口。若将来允许朋友打开链接，独立传音乐也可免装麦克风设备，代价是收听方多一步并需要另一条网络连接。
- **客户端自带的分享**。[Discord Go Live](https://support.discord.com/hc/en-us/articles/360040816151-Go-Live-and-Screen-Share)在 Windows 可以随应用窗口分享声音，收听者要进入直播流。可用来比较同一首歌走语音和直播时的听感。它会共享画面，不适合替代本项目的纯音频按钮。
- **Discord 服务器语音频道的特例**。在服务器允许的情况下，可研究由机器人作为独立成员发送音乐，人声仍走用户自己的客户端。这样可以保持原麦克风，也不需要本机扩展。要取得[连接与发言权限](https://docs.discord.com/developers/topics/permissions)，支持[语音连接、Opus 和端到端加密](https://docs.discord.com/developers/topics/voice-connections)。这条线需要额外的服务与授权，不能覆盖微信、QQ 或普通一对一私聊。若仅希望少点几下，Discord RPC 还值得单独试验。官方文档说明控制程序断开后会恢复原来的语音设置，重连时可能重新应用上次配置，需避免重连时意外切走用户麦克风。

### 看上去像捷径的功能

- [硬件立体声混音与 WASAPI 回环](https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording)都能取播放声。前者由具体声卡提供录音输入，后者可供 SameHear 自己读取。通话软件无法直接从 SameHear 内存里的回环缓冲区取声。若用 Realtek 做试验，仅把测试播放器送往 Realtek，通话回放留在 EarPods。先确认物理扬声器可能出声、没有其他应用共用 Realtek，且客户端可独立选择输入。这条测试绕开 SameHear，不能证明原麦克风扩展可用。
- [Windows 11 回声消除的辅助输入](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/windows-11-apis-for-audio-processing-objects)由音频引擎提供一路播放端参考信号，用来识别回声。它可能包含对方说话声，不能拿它当指定播放器的实时输入。
- [DeviceTopology](https://learn.microsoft.com/en-us/windows/win32/coreaudio/device-topologies) 能查询硬件已有的控制节点。混音节点可能只通往耳机监听，必须看连接方向。Windows 音量合成器和「侦听此设备」改变的也是播放路径。它们不能凭空增加麦克风的可写入口。
- [DirectShow 采集过滤器](https://learn.microsoft.com/en-us/windows/win32/directshow/writing-capture-filters)要求接收端使用相应的采集框架。不能据此假定其他按系统录音设备选麦克风的通话客户端也能枚举它。微软已把 DirectShow 列为旧技术。

## 3. 原麦克风扩展值得研究到哪一步

**Soundpad 提供了产品参考。** [手册第 1、2、4、6 章](https://www.leppsoft.com/soundpad/en/help/manual/complete/)说明它需要管理员安装，默认配置当前录音设备，系统会加载它的驱动扩展 `UniteFx.dll`。用户换麦克风后可能要重新配置。手册没有公开当前各个设备所用的精确处理位置，不能把它直接归为某一种 APO。

**Somike 提供了更直接的代码参考。** [项目说明](https://github.com/Eric-MR/somike)和[作者的可行性报告](https://github.com/Eric-MR/somike/blob/main/docs/feasibility.md)描述了完整路径。它按进程读取实时音频，经共享缓冲区送到物理麦克风的端点效果。核对 v1.0.0 的 [APO 音频回调](https://github.com/Eric-MR/somike/blob/v1.0.0/src/apo/injector_apo.cpp#L353-L389)、[混音处理](https://github.com/Eric-MR/somike/blob/v1.0.0/src/dsp/src/injector.cpp#L82-L130)和[缓冲区读取](https://github.com/Eric-MR/somike/blob/v1.0.0/src/dsp/src/ring_reader.cpp#L35-L104)，可以看到它怎样在分享端停止更新时保留原始人声，以及怎样丢弃上次会话的残留音频。作者报告其早期流效果方案在使用 RAW 的 Discord 测试中没有传出音乐，这是优先核对客户端录音模式的理由。该观察仅对应作者的测试环境，尚未在本机安装验证。

### 选哪一个混音位置

按[微软的 APO 架构](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-processing-object-architecture)，共享模式的录音从设备往应用方向大致经过下列处理。具体设备可能省略一些步骤。

```text
真实麦克风 → 端点效果 EFX → 按录音模式分开 → 模式效果 MFX → 按音频流分开 → 流效果 SFX → 通话软件
```

| 候选位置 | 音乐可能送到哪里 | 建议 |
| --- | --- | --- |
| 流效果 SFX | 每条非 RAW 录音流有自己的处理实例。按流处理本身不能确定这条流属于哪个程序 | 优先验证。若能放在系统语音处理之后，有机会减少音乐被系统降噪压掉的情况。客户端仍可再次处理 |
| 模式效果 MFX | 所有映射到同一处理模式的流，例如两款同时通话的软件 | 对照验证。尝试仅允许通信模式并跳过 RAW。需要证明设备确实使用该模式，且不会挤掉原有降噪 |
| 端点效果 EFX | 同一设备上经过该效果的各条录音流，可能包括同时运行的会议、语音输入和录音软件 | 可解释 Somike 的覆盖面。影响范围大，混入后还可能再被降噪，暂不作为默认产品方案 |

注意两个容易混淆的条件。

1. **能进入某条录音路径，不代表适合改动它。** 微软说明 EFX 位于不同模式分开之前，能影响 RAW 录音。同时，[RAW 采集规范](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-signal-processing-modes)只允许为校平频率响应做线性均衡。混入另一条音乐不符合这个约束。SameHear 应让 RAW 保持原样。若客户端只用 RAW、独占方式或者关闭了相关效果，就把原麦克风方案标为不适用，避免尝试强制接管。
2. **选择播放器只限定了来源。** [APO 初始化参数](https://learn.microsoft.com/en-us/windows/win32/api/audioengineextensionapo/ns-audioengineextensionapo-apoinitsystemeffects3)包含模式和设备等信息，没有直接给出接收程序的进程号。即使做成 SFX，在验证可靠的逐应用匹配前，也无法保证「只有微信收到」。检测到多个录音程序或无法判断接收范围时，应明确提示风险。用户要求干净录音时，优先让通话单独选用混音输入。

### 安装和兼容性可能决定能否上线

- **实际安装成本**。用户态 APO 可以沿用原来的录音设备名称，首次仍需要安装和关联音频组件。微软的[组件化安装方案](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/implementing-audio-processing-objects)把 APO 作为音频设备的子组件，由驱动关联。设备管理器可出现音频处理组件，用户的麦克风列表可保持不变。需要验证兼容硬件、签名、[Windows 11 分发要求](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/deploying-audio-processing-objects)、升级和卸载。不能承诺在所有声卡上自动生效。
- **现有音效共存**。在 Windows 11 24H2 及以后，[微软说明](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/pkey-devices-audiodevice-microphone-eqcoefficientsdb)启用 Voice Clarity 或 Windows Studio Effects 时会替换厂商提供的软件 APO。第三方 [Aec3APO](https://github.com/msdx321/Aec3APO) 展示了用音效包扩展麦克风的实验，但其用途是回声消除和降噪。独立软件能否把混音效果打包后在各声卡稳定选择、保留原有效果，仍需验证。
- **不可直接照搬的部分**。Somike 作者说明其直接改写音频端点配置的方式缺乏正式支持，驱动升级也可能重置配置。SameHear 不应自动修改受保护的端点设置、覆盖厂商效果或要求用户降低系统安全策略。合规安装和可恢复性应先于 UI 集成验证。

## 4. 这台电脑能走哪条路

**本机暂未发现已验证的免配置入口。** 核查环境为 Windows 11 x64，系统报告 Build 26300.10248。使用端点枚举、只读硬件拓扑和[音效发现接口](https://learn.microsoft.com/en-us/uwp/api/windows.media.effects.audiocaptureeffectsmanager.getaudiocaptureeffects?view=winrt-26100)检查。这里只描述检查时的配置。

| 本机输入 | Windows 报告的通信类默认效果 | 判断 |
| --- | --- | --- |
| EarPods，默认输入和默认通信输入 | 回声消除、降噪、自动增益、深度降噪。支持 RAW | 配置中有关联微软 Voice Clarity 的记录。优先验证扩展共存和客户端降噪。拓扑里可见的 SUM / SUPERMIX 分支通往播放端，未发现可直接写入录音端的独立音乐输入 |
| Realtek 麦克风 | 回声消除、降噪。支持 RAW | 可见 Realtek 自带的音频效果。作为不同驱动的对照，不能假定和 EarPods 的处理相同 |
| ToDesk Virtual Audio | 未列出这类效果，未报告支持 RAW | 与播放端同名也不能证明两者互通。未确认本地回环语义，不自动使用远程软件设备 |
| Realtek 立体声混音 | 当前禁用 | 保留为单独的免新增设备试验。这次没有启用 |

两支物理输入在 RAW 查询下都返回空效果列表。媒体类默认查询时 EarPods 报告降噪，Realtek 报告回声消除和降噪。这些结果说明音频类别会影响可见的处理，无法反推出微信、QQ 或 Discord 选了哪一类，也无法证明某个音效对实际音频做了多少处理。本机存在 Equalizer APO 1.3.2，未发现它已关联上述两个活动录音端。没有发现匹配的 VB-CABLE。

### 复查设备

用 Windows PowerShell 5.1 在仓库根目录运行[只读查询脚本](../scripts/inspect-capture-effects.ps1)。脚本只列出当前可枚举录音设备、默认角色、RAW 支持状态和两类音效，输出 JSON 到控制台。它不打开音频流，也不会上传结果。硬件拓扑、禁用设备和音效包关联是这次另外查过的项目，不在脚本里。

```powershell
powershell.exe -NoProfile -File .\scripts\inspect-capture-effects.ps1
```

本机验证得到 10 条记录，查询均成功。空数组代表未报告效果，错误码非空表示查询失败。未知或不支持 RAW 的设备会跳过 RAW 查询。输出包含本地设备名，分享诊断报告前可自行删去。

## 5. 原麦克风方案的验证进度

[离线混音](apo-lab.md)和[接收范围实验](apo-receivers.md)已完成。[模拟通话](SameHear-apo-call.wav)在第 5 秒停止音乐，之后的人声与[普通录音](SameHear-apo-recording.wav)逐帧相同。只按模式放行时，两条通信流都能收到音乐。启用保护后，第二个模拟通信实例加入会撤销分享，效果重新启用也不会恢复旧权限。Windows 测试程序直接调用了实验用音频处理接口，并验证了另一个写入进程退出时的超时处理。已经记录本机音效配置，尚未验证真实通话的流归属及扩展安装，B 节的实机步骤尚未执行。

**建议暂缓开发自有虚拟声卡，也不在主界面增加设备选项。** 先验证以下方案，每一步都有明确的停止条件。

### A. 分开测试音乐来源和通话输入

保留现有 Rust 采集、多个来源合并、音量和防回声逻辑。为两种通路划分不同职责。

```text
原麦克风扩展
播放器 → SameHear 只送音乐副本 → 临时缓冲区 ─┐
原麦克风 → Windows 原有人声处理 ────────────┴→ 扩展混合 → 兼容的通话录音流

独立混音输入
播放器 → 音乐副本 ─────┐
麦克风 → 经用户开启 ───┴→ 现有 Rust 混音器 → 已选的独立输入 → 通话
```

第一条是希望验证的排列顺序。原麦克风由通话程序打开，桌面应用不要再开一次麦克风，也不能把已经含人声的混音再送入扩展。通用 APO 有一个输入和一个输出，图中的音乐副本来自另行设计的内存通路。原型的「我的麦克风 · 已关」在这种模式下会误导用户，应改成「人声由通话软件控制」。停止分享只撤掉音乐，用户的静音状态应保持不变。

离线验证已覆盖 48 kHz 双声道音乐转到不同采样率和声道数的模拟人声输入、并发接收、缓冲不足、正常停止、写入进程异常退出及模拟登录会话不匹配。真实播放器退出和多用户切换仍需实测。按[微软实时要求](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/implementing-audio-processing-objects)，音频回调不能等待锁、做文件读写或依赖可分页内存。共享缓冲方式能否满足该要求需要单独验证。

### B. 在获准的测试环境验证，按结果决定是否继续

| 步骤 | 通过条件 | 失败后如何处理 |
| --- | --- | --- |
| 1. 确认接收范围 | 找到能把目标客户端和效果实例对应起来的证据，能识别多条流、重拨和跨进程会话 | 若只能区分模式，保持原声。需要单独隔离时评估独立输入 |
| 2. 只启用直通的扩展 | 可按支持的方式安装、启用、停用、卸载，不新增录音输入，不改默认设备，不丢原有音效 | 不能恢复原状或只能破坏原配置就停止这一路 |
| 3. 验证真实通话 | 微信、QQ、Discord 分别保留默认音效，手机接听。使用[同一句报数和同一段伴奏](SameHear-call-60s.wav)，比较第 10–20 和 30–40 秒。人声停后音乐连续，停止后还能聊天 | 先区分扩展没有生效和客户端过滤音乐。后者要单独对照降噪、语音激活等设置，换驱动也可能无效 |
| 4. 检查故障和重拨 | 麦克风拔出、切换、锁屏、音频服务重启、程序崩溃后停止送音乐。不会自动换设备或恢复分享。重拨不需要重选设备 | 不能确认设备或无法恢复就保持普通语音，不显示「正在分享」 |

现有[通话测试](call-check.md)第一轮可以用虚拟线和预混样本保持真实麦克风关闭。**验证原麦克风扩展的完整路径需要测试客户端实际打开那支麦克风**，这一步留到允许实测后。只测原声透传时也有这个区别。硬件静音、系统静音和通话软件静音要分别验证，不以出现静音数据块来推断用户意图。

### C. 把选择留在后台

- 首次使用只展示一个可执行建议。若已有经过验证的通路，直接显示「选择要分享的应用」。需要安装扩展时说明影响的麦克风、是否会暂时中断声音、怎样移除，通话中避免重启音频服务。
- 平时只保留「选择播放器」「开始分享 / 停止分享」和分享音量。持续显示正在分享的来源和送往的输入。全系统声音另行确认，单应用失败时不扩大范围。
- Windows 11 24H2 及以后，若设备提供[稳定端点标识](https://learn.microsoft.com/en-us/windows/win32/coreaudio/endpoint-id-strings)，可用它在系统或驱动更新后找回上次的麦克风。重新确认扩展依然有效后才显示可用，不按同名匹配，不自动开麦或续传。
- 扩展无法工作、不能保护其他录音或用户希望只分享音乐且保持物理麦克风关闭时，才提示使用独立输入。已有可用设备就复用。微软 [SysVAD](https://learn.microsoft.com/en-us/samples/microsoft/windows-driver-samples/sysvad-virtual-audio-device-driver-sample/) 示例用测试音模拟采集，不提供可直接交付的实时混音通路。
- 即使最后用独立输入，也先让用户在通话客户端内选一次并验证重拨。若客户端跟随默认设备，才测试 Windows 的[按应用设定输入偏好](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/default-audio-endpoint-selection)。不要改全局默认麦克风。独立输入依靠 SameHear 传送人声，退出前要提醒恢复原输入，防止下次拨号无声。
