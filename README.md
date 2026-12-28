# 片屿媒体整理 · MyMedia Organizer

[![持续集成](https://github.com/guangl/mymedia-organizer/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/guangl/mymedia-organizer/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-2024-934729)](Cargo.toml)
[![Apache 2.0](https://img.shields.io/badge/license-Apache--2.0-2767bc)](LICENSE)
[![正式版](https://img.shields.io/github/v/release/guangl/mymedia-organizer)](https://github.com/guangl/mymedia-organizer/releases/latest)

用片名、年份和季集信息生成相对路径，比较多个版本的质量，在本地预览并创建硬链接。可独立使用命令行、标准输入或 HTTP。[片屿](https://github.com/guangl/my-media)直接依赖[核心库](core)，无需额外部署服务或共享数据库。

[快速开始](#快速开始) · [HTTP 与标准输入](#http-与标准输入) · [OpenAPI 3.1](openapi.json) · [验证](#验证)

[完整手册](https://guangl.github.io/mymedia-organizer/) · [容器镜像](https://github.com/guangl/mymedia-organizer/pkgs/container/mymedia-organizer) · [离线下载](https://github.com/guangl/mymedia-organizer/releases/latest) · [发布与回退](https://guangl.github.io/mymedia-organizer/#release)

[版本记录](CHANGELOG.md) · [使用帮助](SUPPORT.md) · [参与贡献](CONTRIBUTING.md) · [安全政策](SECURITY.md) · [第三方声明](THIRD_PARTY.md)

## 快速开始

使用稳定版 Rust，在仓库根目录运行 `cargo install --locked --path .`。只需 HTTP 接口时，可以直接启动 Linux AMD64 或 ARM64 容器。服务没有内置鉴权，示例仅向本机开放端口。

```sh
docker run --rm --read-only --cap-drop ALL -p 127.0.0.1:8792:8792 ghcr.io/guangl/mymedia-organizer:v1.0.0
```

自行构建时运行 `docker build -t mymedia-organizer .`，然后把上述命令的镜像名改为 `mymedia-organizer`。

## 本地操作

使用 `plan` 生成相对路径，模板必须包含 `{title}`。可选字段有 year、season、episode、quality、group、tags、clean。使用 `assess` 评估一组候选版本，按分辨率、HDR、字幕和音轨等给出保留建议。时长差异过大、剪辑版本不一致或评分相同时不推荐。HTTP 只返回结果，不写磁盘。

```sh
mymedia-organizer preview old.mkv Film.mkv
mymedia-organizer link old.mkv Film.mkv
```

仅本地 `link` 在同一目录内创建硬链接，要求源为普通文件，目标不存在。硬链接共享文件内容。不会删除、覆盖或移动源文件。批量移动、回滚和关联文件同步仍由 MyMedia 管理。

## HTTP 与标准输入

执行 `mymedia-organizer serve`，默认仅监听回环地址。服务没有身份认证，不要直接暴露到公网。[接口定义](openapi.json) 与标准输入共用相同请求结构。无参数启动时读取一份 JSON。

```sh
curl -fsS http://127.0.0.1:8792/v1/organizer -H 'Content-Type: application/json' \
  --data '{"action": "plan", "template": "{title}/{title} ({year})", "fields": {"title": "Film", "year": "2026"}}'
```

## 验证

准备稳定版 Rust、Python 3、FFmpeg、cargo-llvm-cov 0.8.7 和带 llvm-tools-preview 的 nightly-2026-12-20。执行 `bash ci/verify.sh` 完成静态检查、覆盖率验证及本地 TCP 冒烟测试。

`bash ci/coverage.sh` 对 src 和 core/src 的行、函数、分支按原始计数要求 100%，检查 [命令行场景](tests/scenarios.txt) 和 [Rust 测试清单](tests/rust-cases.txt)。HTTP 用内存连接验证真实请求解析、错误恢复和关闭。TCP 冒烟测试另需允许绑定本地端口。

## 源码导览

[服务入口](src/main.rs)负责监听与 HTTP 路由，[操作实现](src/operation.rs)负责输入和输出，[核心库](core/src)实现媒体规则。回归用例见 [tests](tests/)。

本项目采用 [Apache License 2.0](LICENSE)，请保留[署名声明](NOTICE)。

[文档站](docs/)由 [Pages 工作流](.github/workflows/pages.yml)验证并发布。修改后运行 `python3 tests/check_site.py` 和 `node --check docs/site.js`。
