# WeQuant 网页界面

WeQuant 的浏览器界面，用 React、TypeScript（strict）和 Vite 写成。页面上的每个数字都来自本机的后端；界面只负责换算单位和排版。

怎样安装和启动整个程序，见仓库根目录的 [README](../README.md)。

## 开发

需要 Node.js 22 或更新，以及 Rust（后端 `wq` 在仓库根目录用 `cargo build -p wq-cli` 编译）。

```bash
npm ci                  # 安装依赖
npm run dev             # Vite 开发服务器 http://127.0.0.1:5173，/api 转发到 WQ_API_PORT 指定的端口
npm run typecheck       # 类型检查
npm test                # 单元测试
npm run e2e             # 端到端测试：编译 wq、造演示数据，再用本机的 Chrome 跑 Playwright
npm run build           # 类型检查后构建到 dist/，wequant serve 会托管它
```

- 开发时先造一份演示数据：`../target/debug/wq demo 演示数据目录`，再在另一个终端启动后端：`node scripts/wq-bridge.mjs --wq ../target/debug/wq --home 演示数据目录 --port 8731`。然后在 `frontend/.env.local` 里写上 `WQ_API_PORT=8731`，开发服务器就会把 `/api` 转发过去。
- `contract/service-models.schema.json` 由后端生成（`wequant schema --json`），前端不手改它。后端的模型变了以后，运行 `npm run gen:types`，重新生成 `src/api/` 下的类型和接口表。
- `src/api/http.ts` 是唯一直接和后端通信的代码。它会自动取得后端启动时生成的令牌；后端重启、令牌变了，它会重新取一次。

## 约定

- 股票代码带交易所后缀（`600000.SH`）。价格和金额的单位是元，成交量的单位是股。缺失的值显示为“—”，不显示成 0。
- 用户看到的文字都放在 `src/i18n/`。
- 颜色用 `src/styles/tokens.css` 里的 CSS 变量。主题有浅色、深色、跟随系统三种，涨跌色可以选红涨绿跌或者反过来。
- 仓库里不放真实行情数据。单元测试用编出来的数字，端到端测试用合成的演示数据。
