# Wavora

[English](README.md) | **简体中文**

[![CI](https://github.com/ming2k/wavora/actions/workflows/ci.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/ci.yml)
[![Release](https://github.com/ming2k/wavora/actions/workflows/release.yml/badge.svg)](https://github.com/ming2k/wavora/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Wavora 是一款面向 **Linux** 的纯本地音乐播放器，原生支持 **Wayland**。音乐库、歌单和播放记录都保存在本机，可离线使用。

## 主要功能

- **可扩展视效（VFX）** — 画面随音乐的频谱和响度实时变化。在「设置 → 视效」中可调节内置的「流光渐变」，也可[导入自定义视效包](docs/reference/visuals.md#installing-packs)（`.wvfx` 或 `.zip`）。
- **音效（SFX）** — 内置 [15 段均衡器（EQ）](docs/reference/configuration.md#equalizer)，支持预设和逐频段调节。还可调整前级增益、声场宽度，开启峰值限幅。
- **[歌词](docs/reference/lyrics-format.md)** — 读取音频内嵌歌词及同名 TTML、LRC 文件，支持逐行同步、逐字高亮、和声与译文，也可自由滚动阅读纯文本。
- **音乐库** — 自动跟踪本地目录变化，移动或重命名文件后保留歌单和播放记录。支持以 M3U8 或 JSON 格式[导入和导出歌单](docs/how-to/playlists.md)。
- **音频播放** — 支持 0.5× 至 2× 变速不变调，可播放 FLAC、MP3、WAV、AAC、M4A（AAC 或 ALAC）、Ogg Vorbis 和 Ogg Opus。
- **桌面媒体控制** — 支持通过兼容 MPRIS 的桌面环境或 `playerctl -p wavora play-pause` 控制播放。同一会话总线上的客户端可读取当前曲目信息、本地文件 URI、缓存封面和[纯文本歌词](docs/reference/lyrics-format.md#desktop-lyrics-over-mpris)。[支持范围与限制](docs/adr/0019-mpris.md)

## 下载与运行

运行 `uname -m` 查看架构，再从[发行页面](https://github.com/ming2k/wavora/releases/latest)下载对应的 Linux 压缩包（`x86_64` 或 `aarch64`）。在解压目录中运行 `./bin/wavora`。如需启动时扫描音乐目录，可将路径作为参数传入。

```bash
./bin/wavora ~/Music
```

Wavora 内置 Noto Sans SC 和 Cormorant Garamond。在「设置 → 系统 → 字体与排版」中，可选择系统字体或导入 TTF、OTF、TTC 文件。部分文字和表情符号仍需系统字体支持。
其他依赖见[运行环境要求](docs/how-to/build-and-run.md#install-a-release-tarball)。

[使用文档](docs/index.md) · [项目治理](docs/governance.md)

## 许可证

[MIT](LICENSE)
