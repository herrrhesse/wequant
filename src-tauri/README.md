# WeQuant 桌面版（src-tauri）

用 Tauri 2 做的桌面窗口，里面是和浏览器里同一套界面。桌面版不开网络端口，界面通过 Tauri 的进程内通信直接调用后端。现在还在开发中：后端只接入了少数几项操作，其余操作在 App 里会提示“桌面版还不能做这一步”。

## 构建

- Linux 需要 `libwebkit2gtk-4.1-dev librsvg2-dev`。Windows 只需要 Rust 和 Node。
- 安装 Tauri 命令行：`cargo install tauri-cli --version 2.13.0 --locked`。
- 桌面版不在默认构建里，单独编译或测试要加 `-p wq-app`，例如 `cargo test -p wq-app`。

## 开发窗口

窗口加载 Vite 开发服务器，Vite 再把 `/api` 转给 Python 版的 `wequant serve`：

1. `uv run wequant serve --port 8731`
2. 在 `frontend/` 里：`WQ_API_PORT=8731 npm run dev`（必须在 127.0.0.1:5173）
3. 在 `src-tauri/` 里：`cargo tauri dev`

## 安装包

`cargo tauri build` 先构建界面，再把安装包写到 `target/release/bundle/`：Windows 上是 NSIS 安装程序（装在当前用户的目录里，不需要管理员权限），Linux 上是 deb。GitHub Actions 在两个系统上都会构建一遍，并测试自动更新。

安装程序的中文和英文提示在 `src-tauri/nsis/`。它们是 Tauri 自带语言文件的副本，只改了一句：装不上 WebView2 时，提示用户连上网络后重新运行安装程序。升级 Tauri 后，`tools/desktop/ci.py build` 会检查这两个文件是否仍然定义了安装程序用到的每一条提示。

装好的 App 启动时会在后台检查新版本，一直开着的话每天再查一次；有新版本时，页面底部会显示版本号和更新说明。也可以在“关于”里点“检查更新”。安装前一定先问；有后台任务（建库、更新、回测等）在运行时不装，等任务结束后再问一次。有后台任务时关窗口，也会先问要不要停下。

发布：推一个和 `Cargo.toml` 版本一致的 tag（如 `v0.2.0`），`.github/workflows/release.yml` 会用发布密钥签名，建一个草稿 release，检查后手动发布。发布密钥的公钥在 `tauri.conf.json` 的 `plugins.updater.pubkey`，私钥放在仓库的 secrets 里；缺任何一个，发布都会失败。

## 第三方许可证

`frontend/public/THIRD-PARTY-LICENSES.md` 列出桌面版用到的所有开源组件及其许可证全文。它随安装包一起安装，在界面底部的“关于”里也能查看。改了依赖以后，先在 `frontend/` 里运行 `npm run build`，再运行 `python tools/desktop/licenses.py`（需要 cargo-about 0.9.3），然后提交更新后的文件。
