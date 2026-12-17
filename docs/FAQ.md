# 安装与常见问题

[回到首页](../README.md) · [下载 Beta 11](https://github.com/qingyingxy/SameHear/releases/tag/v1.0.0-beta.11) · [首次配置图解](首次通话分享.png) · [使用指南](使用指南.md)

## 安装版和便携版怎么选

Beta 11 面向 Windows 11 x64。两个包功能相同，均需要 [Microsoft Edge WebView2 运行时](https://developer.microsoft.com/microsoft-edge/webview2/)。GitHub 自动提供的 Source code 是源码包。

| 选择 | 怎么用 |
| --- | --- |
| [安装版 MSI](https://github.com/qingyingxy/SameHear/releases/download/v1.0.0-beta.11/SameHear-1.0.0-beta.11-x64.msi) | 推荐日常使用。安装到当前用户，从开始菜单打开。Windows 安装记录中的版本号为 `0.99.11`，对应 Beta 11 |
| [便携版 ZIP](https://github.com/qingyingxy/SameHear/releases/download/v1.0.0-beta.11/SameHear-1.0.0-beta.11-x64-portable.zip) | 完整解压，保留 `WebView2Loader.dll`，再运行同目录的 `SameHear.exe`。偏好仍保存在本机 |

**升级前**，点「全部停止」，从托盘退出旧版。安装版运行新 MSI，便携版解压到新目录。已有可用的 VB-CABLE 时，无需重复安装驱动。

## 如何校验下载文件

Beta 11 的程序和 MSI 尚未做代码签名，Windows 可能显示「未知发布者」。请从[项目发布页](https://github.com/qingyingxy/SameHear/releases/tag/v1.0.0-beta.11)下载。在文件所在文件夹打开 PowerShell，按下载的版本选择一条命令。

```powershell
# 安装版
Get-FileHash -Algorithm SHA256 -LiteralPath .\SameHear-1.0.0-beta.11-x64.msi
# 便携版，解压前检查
Get-FileHash -Algorithm SHA256 -LiteralPath .\SameHear-1.0.0-beta.11-x64-portable.zip
```

将输出的 64 个十六进制字符与 [SHA256SUMS.txt](https://github.com/qingyingxy/SameHear/releases/download/v1.0.0-beta.11/SHA256SUMS.txt) 中同名文件的值逐位比较，忽略大小写。若不一致，请勿运行。校验值用于核对文件内容，无法证明发布者身份。请保留系统安全防护。

## 一定要安装 VB-CABLE 吗

**本机试用不需要。** 点「先在本机试用」，可在「设置 → 测试」里进行无声的模拟通话，或使用「本机混音试听」听 5 秒混音。

**通话分享需要放歌方电脑装有可用的 VB-CABLE。** 对方不用安装。SameHear 启动时只检查设备，缺少时在首页提示。点「配置通话分享」后，再点「下载并安装 VB-CABLE」才会从 [VB-Audio 官网](https://vb-audio.com/Cable/) 获取驱动。两个下载包都不含驱动。

先结束通话和录音，再按提示授权管理员权限。在原厂安装器里点 **Install Driver**，安装完成后按提示手动重启。看到 **Remove Driver** 时请取消并检查已有设备。若提示校验失败，请勿运行该文件。[安装与恢复细节](轻量通话安装.md#安装与恢复)

## 装好后没声音或出现回声怎么办

驱动安装后，Windows 可能更改默认输入或输出。打开「设置 → 系统 → 声音」，分别检查系统和通话软件。

| 在哪里设置 | 麦克风 | 扬声器 |
| --- | --- | --- |
| Windows 默认设备 | 真实麦克风 | 耳机或音箱 |
| 微信、QQ、Discord 等通话软件 | SameHear 显示的虚拟麦克风，通常为 **CABLE Output** | 自己的耳机 |

检查播放设备 `CABLE Input` 和录音设备 `CABLE Output` 是否都已启用，回 SameHear 点「重新检查设备」。为避免把对方的声音传回去，优先选单个播放器。分享整个播放设备时，要把通话声音放到另一台设备上。

## 对方听不到音乐怎么办

1. 确认播放器正在播放，SameHear 选对了来源，分享音量大于零。回到「配置通话分享」，检查是否已切到通话分享。
2. 如果出现「暂无接入」，核对通话软件的麦克风输入和静音开关。若出现「接入已变化」，先确认哪些程序正在使用虚拟麦克风。只剩预期的程序后再手动恢复。
3. **本机清晰、对方听到的歌声断续**时，先用「本机混音试听」对比。如果通话软件允许，试着调低降噪，或切换到音乐模式。降噪、回声消除、编码和网络都会影响接听端，SameHear 无法控制这些处理。[通话听感检查](call-check.md)

## 怎样确认停止了采集

把音量拉到零只会静音。只想停止音乐时点「停止分享音乐」，关闭人声用麦克风开关。通话结束请点 **全部停止**。同一虚拟麦克风可能被多个程序使用，挂断、试麦或换人不一定会改变 Windows 录音会话。[查看各操作的采集范围](使用指南.md#哪些声音会被读取)

## 退出或卸载后如何正常通话

先将通话软件的麦克风切回真实麦克风。安装版可从 Windows「设置 → 应用 → 已安装的应用」卸载，便携版退出后可删除解压目录。单独安装的 VB-CABLE 和本机偏好会保留。

还有问题可以[提交反馈](https://github.com/qingyingxy/SameHear/issues/new/choose)。请写明版本、通话软件、问题出现在哪一端和操作步骤。公开反馈中请勿上传通话录音、账号、聊天内容或未脱敏的日志。
