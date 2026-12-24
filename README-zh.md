# Wavora

[English](README.md) | **简体中文**

[![CI](https://github.com/ming2k/wavora/actions/workflows/ci.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/ci.yml)
[![Release](https://github.com/ming2k/wavora/actions/workflows/release.yml/badge.svg)](https://github.com/ming2k/wavora/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

本地优先、视觉沉浸的音乐播放器。原生 Wayland + Vulkan 界面由
[Optics](https://github.com/ming2k/optics) 图形栈渲染，本地解码音频，
配合音频驱动的视觉舞台。

脚本和 AI 可以用 `wavora library search` 查询本地曲库，通过 `wavora playlist import --stdin` 创建歌单。参见[操作示例](docs/how-to/playlists.md#creating-playlists-with-an-agent)和[命令参考](docs/reference/cli.md#headless-commands)。

## 演示

<!-- 视频通过 GitHub issue 评论框上传，得到 user-attachments 链接，单独成行即可自动嵌入 -->
https://github.com/user-attachments/assets/ef64b155-e253-45b8-aa9d-d9e8a723a622

## 下载

下载 [Linux x86-64 可执行文件](https://github.com/ming2k/wavora/releases/latest/download/wavora-x86_64-linux)和 [SHA-256 校验文件](https://github.com/ming2k/wavora/releases/latest/download/wavora-x86_64-linux.sha256)，在下载目录执行以下命令。

```bash
sha256sum -c wavora-x86_64-linux.sha256
chmod +x wavora-x86_64-linux
./wavora-x86_64-linux
```

如需桌面集成，请从 [Releases](https://github.com/ming2k/wavora/releases) 下载压缩包。
每个压缩包静态链接 Optics，附带二进制、桌面入口、图标和 AppStream 元数据。
安装方式（解压后进入目录执行）：

```bash
# 解压压缩包后，在其根目录内执行：
PREFIX=${PREFIX:-$HOME/.local}
install -Dm755 bin/wavora "$PREFIX/bin/wavora"
install -Dm644 share/applications/com.hihusky.wavora.desktop \
    "$PREFIX/share/applications/com.hihusky.wavora.desktop"
install -Dm644 share/icons/hicolor/scalable/apps/com.hihusky.wavora.svg \
    "$PREFIX/share/icons/hicolor/scalable/apps/com.hihusky.wavora.svg"
for size in 16 24 32 48 64 128 256; do
    install -Dm644 "share/icons/hicolor/${size}x${size}/apps/com.hihusky.wavora.png" \
        "$PREFIX/share/icons/hicolor/${size}x${size}/apps/com.hihusky.wavora.png"
done
install -Dm644 share/metainfo/com.hihusky.wavora.metainfo.xml \
    "$PREFIX/share/metainfo/com.hihusky.wavora.metainfo.xml"
```

系统安装可覆盖 `PREFIX`（如 `PREFIX=/usr/local sudo -E`）。
运行时仍需系统提供 libopus/Vulkan/Wayland/GStreamer 1.20+。

## 构建

需要 Rust ≥ 1.92、GCC 15+（或 Clang 19+）、Meson ≥ 1.8、Ninja、libclang、Slang (`slangc`)、Vulkan 1.3、Wayland、libopus 和 GStreamer 1.20+。

```bash
git clone https://github.com/ming2k/wavora.git
cd wavora
cargo build --release --locked
```

从源码检出的贡献者：参见[开发环境配置](docs/dev/setup.md)了解 `cargo run` 迭代工作流。

## 运行

```bash
cargo run --release -- ~/Music
cargo run --release -- --visuals
```

全部启动参数与命令行用法见 [CLI 参考](docs/reference/cli.md)。

## 文档

[完整文档](docs/index.md) 涵盖系统架构、配置、视觉、歌词和音轨身份。

## 许可证

[MIT](LICENSE)
