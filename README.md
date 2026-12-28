# 片屿媒体整理 · MyMedia Organizer

[![持续集成](https://github.com/guangl/mymedia-organizer/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/guangl/mymedia-organizer/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-2024-934729)](Cargo.toml)
[![Apache 2.0](https://img.shields.io/badge/license-Apache--2.0-2767bc)](LICENSE)
[![正式版](https://img.shields.io/github/v/release/guangl/mymedia-organizer)](https://github.com/guangl/mymedia-organizer/releases/latest)

用片名、年份和季集信息生成相对路径，比较多个版本的质量，在本地预览并创建硬链接。可独立使用命令行、标准输入或 ConnectRPC。[片屿](https://github.com/guangl/my-media)可调用独立部署的整理服务，也可在进程内调用同一[核心库](core)。独立服务无需挂载媒体目录或连接数据库。

[快速开始](#快速开始) · [ConnectRPC 与标准输入](#connectrpc-与标准输入) · [Protobuf 定义](src/rpc.proto) · [验证](#验证)

[完整手册](https://guangl.github.io/mymedia-organizer/) · [容器镜像](https://github.com/guangl/mymedia-organizer/pkgs/container/mymedia-organizer) · [离线下载](https://github.com/guangl/mymedia-organizer/releases/latest) · [发布与回退](https://guangl.github.io/mymedia-organizer/#release)

[版本记录](CHANGELOG.md) · [使用帮助](SUPPORT.md) · [参与贡献](CONTRIBUTING.md) · [安全政策](SECURITY.md) · [第三方声明](THIRD_PARTY.md)

[文件命名](core/src/naming.rs)负责季目录匹配、命名模板和重名处理。文件读写由宿主执行。

[订阅入库](core/src/intake.rs)接收已核验的下载文件和作品信息，统一生成正片及字幕路径。电影使用默认平铺模板，剧集和番剧复用唯一匹配的季目录，分集使用作品名和季集号。

## 快速开始

使用稳定版 Rust，在仓库根目录运行 `cargo install --locked --path .` 后执行 `mymedia-organizer serve`。默认监听 `127.0.0.1:8792`。也可用当前源码构建容器。服务没有内置鉴权，示例仅向本机开放端口。

```sh
docker build -t mymedia-organizer:rpc .
docker run --rm --read-only --cap-drop ALL -p 127.0.0.1:8792:8792 mymedia-organizer:rpc
```

在主服务中设置 `MYMEDIA_ORGANIZER_URL=http://127.0.0.1:8792`。容器分开部署时请使用可信私网中的服务地址。主服务通过二进制 Protobuf 调用，地址无需附加方法路径。未配置地址时使用本地核心库。已配置的服务不可用时，本次请求报错。旧版 REST 客户端需同步升级。

## 本地操作

使用 `plan` 生成相对路径，模板必须包含 `{title}`。可选字段有 year、season、episode、quality、group、tags、clean。使用 `assess` 评估一组候选版本，按分辨率、HDR、字幕和音轨等给出保留建议。时长差异过大、剪辑版本不一致或评分相同时不推荐。远程服务只返回建议，不写磁盘。

```sh
mymedia-organizer preview old.mkv Film.mkv
mymedia-organizer link old.mkv Film.mkv
```

仅本地 `link` 在同一目录内创建硬链接，要求源为普通文件，目标不存在。硬链接共享文件内容。不会删除、覆盖或移动源文件。批量移动、回滚和关联文件同步仍由 MyMedia 管理。

## ConnectRPC 与标准输入

[OrganizerService](src/rpc.proto) 的每个方法接收一份完整请求并返回一份响应。

| 方法 | 用途 |
| --- | --- |
| `Destinations` | 单次规划整批媒体的相对路径，不含扩展名。主服务按顺序关联源文件，复核路径、冲突与文件版本后执行。 |
| `Compare` | 单次分析多组版本，返回候选索引、推荐原因、版本与轨道告警。服务无需知道本地文件 ID。 |
| `Plan` | 根据字段展开一个模板，便于单独调试。 |
| `Assess` | 根据 `kind` 和 `filesJson` 中的候选记录返回单组评估结果 `groupJson`。 |

批量整理只传命名所需的文件名、相对目录与元数据。私密文件和自动入库保留本地规则。使用 Connect 的 JSON 编码可直接验证模板。

```sh
curl -fsS http://127.0.0.1:8792/mymedia.organizer.v1.OrganizerService/Plan \
  -H 'Connect-Protocol-Version: 1' -H 'Content-Type: application/json' \
  --data '{"template":"{title}/{title} ({year})","fields":{"title":"Film","year":"2026"}}'
```

无参数运行时，标准输入仍使用 `action` 指定操作。

```sh
echo '{"action":"plan","template":"{title}","fields":{"title":"Film"}}' | mymedia-organizer
```

## 验证

准备稳定版 Rust、Python 3、FFmpeg、cargo-llvm-cov 0.8.7 和带 llvm-tools-preview 的 nightly-2026-12-20。执行 `bash ci/verify.sh` 完成静态检查、覆盖率验证及本地 TCP 冒烟测试。

`bash ci/coverage.sh` 对 src、core/src 和 build.rs 的行、函数、分支按原始计数要求 100%，检查 [命令行场景](tests/scenarios.txt) 和 [Rust 测试清单](tests/rust-cases.txt)。ConnectRPC 用内存连接验证真实请求解析、错误恢复和关闭。TCP 冒烟测试另需允许绑定本地端口。

## 源码导览

[服务入口](src/main.rs)负责监听，[ConnectRPC 实现](src/rpc.rs)批量调用核心库，[操作实现](src/operation.rs)负责输入和输出，[核心库](core/src)实现媒体规则。回归用例见 [tests](tests/)。

本项目采用 [Apache License 2.0](LICENSE)，请保留[署名声明](NOTICE)。

[文档站](docs/)由 [Pages 工作流](.github/workflows/pages.yml)验证并发布。修改后运行 `python3 tests/check_site.py` 和 `node --check docs/site.js`。
