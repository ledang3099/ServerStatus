# A02 缺失指标复验（2026-12-12）

样本由 `scripts/test/a02_metrics_mock.py` 提供：以运行中的服务端为模板，`/json/stats.json`
与 `/themes/hotaru/json/stats.json` 返回四个节点：

| 节点 | 数据 | 默认主题 | Hotaru |
|---|---|---|---|
| normal | cpu 23，内存 30%，硬盘 40% | 23% / 30% / 40% | 23% / 30% / 40% |
| missing | 无 cpu、无 load_5，memory_total = 0，hdd_total = 0 | — / — / — | — / — / —，负载 — |
| zero | cpu 0，内存与硬盘已用 0 | 0% / 0% / 0% | 0% / 0% / 0% |
| offline | online4 = online6 = false | - | 维护中（进度条宽度 0） |

视口：1366×800 与 390×844（Chrome 内核，浏览器面板模拟）。页面无 NaN，控制台无脚本错误。

截图：default-1366.jpg、default-1366-missing-expanded.jpg（展开 missing 行，内存/硬盘 0.00B，负载 0.36/—/…）、
default-390.jpg、hotaru-1366.jpg、hotaru-390.jpg。
