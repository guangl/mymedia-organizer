# 参与片屿媒体整理

欢迎修正文档、补充回归用例或改进实现。请遵守[行为准则](CODE_OF_CONDUCT.md)。安全问题请通过[私密报告](SECURITY.md)联系维护者。

## 本地验证

从最新的 `main` 开始，在仓库根目录使用稳定版 Rust。只提交有权公开的合成样例，请勿提交私人片名、目录路径和真实文件清单。

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace
```

同步检查[命令行和标准输入](src/operation.rs)、[ConnectRPC 服务](src/rpc.rs)与[核心库](core/src)。修改字段时更新 [Protobuf 定义](src/rpc.proto)、[使用手册](docs/index.html)和[回归测试](tests/)。新增用例请登记到[命令行场景](tests/scenarios.txt)或[Rust 测试清单](tests/rust-cases.txt)。

按[验证说明](README.md#验证)准备工具，运行 `bash ci/verify.sh`。修改文档后运行 `python3 tests/check_site.py` 和 `node --check docs/site.js`。

## 提交改动

每个拉取请求聚焦一个改动，说明复现条件、验证命令、结果和未测范围。影响客户端或部署时请更新 [README](README.md) 和[版本记录](CHANGELOG.md)，写明兼容性、迁移与回退办法。

修改协议后，用 Buf 1.76.0 重新生成描述符，并将两个文件同步提交。

```sh
(cd src && buf build rpc.proto --as-file-descriptor-set -o rpc.bin)
```
