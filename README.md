# mymedia-organizer · 媒体整理

独立 Rust 应用，可通过命令行、标准输入或 HTTP 调用。MyMedia 直接依赖 [核心库](core)，无需额外部署服务或共享数据库。

## 使用

在本目录执行 `cargo install --locked --path .`。也可运行 `docker build -t mymedia-organizer .`，再执行 `docker run --rm -p 127.0.0.1:8792:8792 mymedia-organizer`。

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
