# WeQuant 桌面版（src-tauri）

用 Tauri 2 做的桌面窗口，里面是和浏览器里同一套界面。桌面版不开网络端口，界面通过 Tauri 的进程内通信直接调用后端。现在还在开发中：后端只接入了少数几项操作，其余操作在 App 里会提示“桌面版还不能做这一步”。

## 构建

- Linux 需要 `libwebkit2gtk-4.1-dev librsvg2-dev`；打 AppImage 还需要 `patchelf file xdg-utils`。Windows 只需要 Rust 和 Node。
- 安装 Tauri 命令行：`cargo install tauri-cli --version 2.13.0 --locked`。
- 桌面版不在默认构建里，单独编译或测试要加 `-p wq-app`，例如 `cargo test -p wq-app`。

## 开发窗口

窗口加载 Vite 开发服务器，Vite 再把 `/api` 转给 Python 版的 `wequant serve`：

1. `uv run wequant serve --port 8731`
2. 在 `frontend/` 里：`WQ_API_PORT=8731 npm run dev`（必须在 127.0.0.1:5173）
3. 在 `src-tauri/` 里：`cargo tauri dev`

## 安装包

`cargo tauri build` 先构建界面，再把安装包写到 `target/release/bundle/`。GitHub Actions 在 Windows 和 Linux 上都会构建一遍，并测试自动更新。

## 第三方许可证

`frontend/public/THIRD-PARTY-LICENSES.md` 列出桌面版用到的所有开源组件及其许可证全文。它随安装包一起安装，在界面底部的“关于”里也能查看。改了依赖以后，先在 `frontend/` 里运行 `npm run build`，再运行 `python tools/desktop/licenses.py`（需要 cargo-about 0.9.3），然后提交更新后的文件。
