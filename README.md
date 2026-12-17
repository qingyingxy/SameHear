# ![SameHear · 边聊天，边放歌](docs/samehear.svg)

用 **SameHear** 在微信、QQ、Discord 或 Oopz 里边聊边放歌。朋友照常接听，无需安装或打开链接。

**[下载 MSI 安装版](https://github.com/qingyingxy/SameHear/releases/download/v1.0.0-beta.11/SameHear-1.0.0-beta.11-x64.msi)**　·　[ZIP 便携版](https://github.com/qingyingxy/SameHear/releases/download/v1.0.0-beta.11/SameHear-1.0.0-beta.11-x64-portable.zip)　·　[版本说明](https://github.com/qingyingxy/SameHear/releases/tag/v1.0.0-beta.11)

Windows 11 x64 · Beta 11　程序和安装包尚未签名，Windows 可能提示未知发布者。[校验文件](docs/FAQ.md#如何校验下载文件)

## 第一次放歌

1. **配置设备**　点「配置通话分享」。缺少 VB-CABLE 时按提示安装并重启，再点「切到通话分享」。
2. **设置通话软件**　麦克风选 SameHear 显示的设备，通常是 **CABLE Output**。扬声器仍选自己的耳机。
3. **开始分享**　放一首歌，点两只猫下方的应用名，选中播放器，点「开始分享」。想说话时再开麦。

选「先在本机试用」可以跳过驱动，试听 5 秒混音。[三步图解](docs/首次通话分享.png) · [界面预览](docs/使用指南.md#第一次通话) · [通话排查](docs/FAQ.md#对方听不到音乐怎么办)

## 分享与隐私

- 可以选一个播放器、多个应用或整个播放设备。整个设备也会分享通知和通话声，建议优先选播放器。
- 音乐和人声分开调，说话时可自动压低音乐。点「停止分享音乐」继续聊，结束时点「全部停止」。
- 手动分享期间，检测到其他程序接入虚拟麦克风会暂停分享。核对程序后再恢复。[了解采集范围](docs/使用指南.md#哪些声音会被读取)

音频在本机处理。唱片外环显示本机电平，微信等软件的降噪仍可能让对方听到的音乐断续。

## 帮助与开发

[常见问题](docs/FAQ.md) · [使用指南](docs/使用指南.md) · [反馈问题](https://github.com/qingyingxy/SameHear/issues/new/choose) · [更新记录](docs/1.0-功能清单.md) · [开发指南](docs/开发指南.md) · [开发流程](CONTRIBUTING.md)

本仓库公开源码，暂未授予开源许可。第三方组件遵循各自的许可条款。
