# Wavora

[English](README.md) | **简体中文**

[![Checks](https://github.com/ming2k/wavora/actions/workflows/checks.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/checks.yml)
[![Linux](https://github.com/ming2k/wavora/actions/workflows/linux.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/linux.yml)
[![Windows](https://github.com/ming2k/wavora/actions/workflows/windows.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/windows.yml)
[![Release](https://github.com/ming2k/wavora/actions/workflows/release.yml/badge.svg)](https://github.com/ming2k/wavora/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Wavora 是一款适用于 **Linux（Wayland）** 和 **Windows 11 x64 和 ARM64** 的本地音乐播放器。音乐库、歌单和播放记录都保存在本机，可离线使用。

## 主要功能

- **视效（VFX）** — 在「设置 → 视效」中调节内置的「流光渐变」，在歌词舞台上观看随音乐变化的画面。Linux 还支持[导入自定义视效包](docs/reference/visuals.md#installing-packs)（`.wvfx` 或 `.zip`）。
- **音效（SFX）** — 内置 [15 段均衡器（EQ）](docs/reference/configuration.md#equalizer)，支持预设和逐频段调节。还可调整前级增益、声场宽度，开启峰值限幅。
- **[歌词](docs/reference/lyrics-format.md)** — 读取音频内嵌歌词及同名 TTML、LRC 文件，支持逐行同步、逐字高亮、和声与译文，也可自由滚动阅读纯文本。
- **音乐库** — 自动跟踪本地目录变化，移动或重命名文件后保留歌单和播放记录。支持以 M3U8 或 JSON 格式[导入和导出歌单](docs/how-to/playlists.md)。
- **音频播放** — 支持 0.5× 至 2× 变速不变调，可播放 FLAC、MP3、WAV、AAC、M4A（AAC 或 ALAC）、Ogg Vorbis 和 Ogg Opus。
- **桌面媒体控制** — 可使用 Windows 系统媒体控件，或在 Linux 上使用兼容 MPRIS 的桌面环境及 `playerctl -p wavora play-pause`。Linux 同一会话总线上的客户端可读取当前曲目信息、本地文件 URI、缓存封面和[纯文本歌词](docs/reference/lyrics-format.md#desktop-lyrics-over-mpris)。[MPRIS 支持范围与限制](docs/adr/0019-mpris.md)

## 下载

在 [GitHub Releases](https://github.com/ming2k/wavora/releases) 选择版本。Linux 和 Windows 使用同一个 `vX.Y.Z` 发布标签。较早的版本可能没有 Windows ARM64 包，或只提供 Linux 压缩包。

| 平台 | 文件 | 用途 |
|---|---|---|
| Linux x86-64 | `wavora-vX.Y.Z-x86_64-linux.tar.xz` | 解压后运行或安装 |
| Linux ARM64 | `wavora-vX.Y.Z-aarch64-linux.tar.xz` | 解压后运行或安装 |
| Windows 11 x64 | `Wavora-X.Y.Z-x64-Setup.exe` | 为当前用户安装 |
| Windows 11 x64 | `Wavora-X.Y.Z-x64-Portable.zip` | 解压后直接运行 |
| Windows 11 ARM64 | `Wavora-X.Y.Z-arm64-Setup.exe` | 为当前用户安装 |
| Windows 11 ARM64 | `Wavora-X.Y.Z-arm64-Portable.zip` | 解压后直接运行 |

`SHA256SUMS` 列出六个包的校验值。每个 Linux 压缩包另附单独的 `.sha256` 文件。Windows 安装包和便携包**默认未签名**。

### Linux

运行 `uname -m` 查看架构，[校验并解压](docs/how-to/build-and-run.md#install-a-release-tarball)对应的压缩包。在解压目录中运行 `./bin/wavora`。如需启动时扫描音乐目录，可将路径作为参数传入。

```bash
./bin/wavora ~/Music
```

如果解压目录中有安装脚本，可运行 `PREFIX="$HOME/.local" scripts/install.sh`，将播放器、字体和桌面入口一起安装到当前用户目录。也可以从[源码构建](docs/how-to/build-and-run.md#build-wavora)，使用 `scripts/build-release.py` 获取经过校验的预编译着色器，无需安装 Slang。

Wavora 内置 Noto Sans SC 和 Cormorant Garamond。在「设置 → 界面 → 字体与排版」中，可选择系统字体或导入 TTF、OTF、TTC 文件。部分文字和表情符号仍需系统字体支持。
其他依赖见[运行环境要求](docs/how-to/build-and-run.md#install-a-release-tarball)。

### Windows 11 x64 和 ARM64

先[校验下载文件](docs/how-to/build-windows.md#download-and-run)，再运行安装程序，或完整解压 ZIP 后打开 `Wavora\bin\wavora.exe`。播放器依赖随包提供的 DLL、插件和字体，不能单独分发 `wavora.exe`。

Wavora 自行绘制标题栏，使用 Direct3D 12 渲染界面。搭载 Optics 0.0.143 的版本支持「流光渐变」，找不到兼容显卡时会自动尝试 [WARP 软件渲染](docs/how-to/build-windows.md#software-rendering-in-a-vm)。如仍在使用 Wavora 0.0.32，请参阅[版本差异](docs/how-to/build-windows.md#choose-the-source-set)。

[使用文档](docs/index.md) · [项目治理](docs/governance.md)

## 许可证

[MIT](LICENSE)
