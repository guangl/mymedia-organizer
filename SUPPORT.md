# 片屿媒体整理使用帮助

先按[快速开始](README.md#快速开始)在本机试用。ConnectRPC 排错请先核对端口 `8792`、请求头 `Connect-Protocol-Version: 1` 与 [RPC 方法名](src/rpc.proto)。主服务使用 `application/proto`，调试时也可使用 `application/json`。

| 现象 | 排查方法 |
| --- | --- |
| 模板无效 | 加入 `{title}`，使用相对路径。模板最多六层、200 字节。 |
| 返回结果没有 recommendation | 复核剪辑版本、时长、像素尺寸、problem 和候选评分，保留原件。 |
| 创建硬链接失败 | 检查源文件类型、同目录权限和目标重名。已有目标不会被替换。 |

排查升级问题时先核对[版本记录](CHANGELOG.md)。记录提交号、系统、部署方式和最小复现步骤，移除私人片名、目录路径和真实文件清单。涉及漏洞时请[私下报告](SECURITY.md)。
