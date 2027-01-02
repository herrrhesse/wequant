# WeQuant 桌面版（src-tauri）

用 Tauri 2 做的桌面窗口，里面是和浏览器里同一套界面。桌面版不开网络端口，界面通过 Tauri 的进程内通信直接调用 Rust 写的后端（`crates/wq-service`），不需要 Python。

## 构建

- Linux 需要 `libwebkit2gtk-4.1-dev librsvg2-dev`。Windows 只需要 Rust 和 Node。
- 安装 Tauri 命令行：`cargo install tauri-cli --version 2.13.0 --locked`。
- 桌面版不在默认构建里，单独编译或测试要加 `-p wq-app`，例如 `cargo test -p wq-app`。

## 开发窗口

窗口加载 Vite 开发服务器，改了界面马上就能看到；操作由窗口里的 Rust 后端做。

1. 在 `frontend/` 里：`npm run dev`（必须在 127.0.0.1:5173）
2. 在 `src-tauri/` 里：`cargo tauri dev`

开发窗口和正式的 App 用同一份设置，也就是同一个数据文件夹。不想动自己的数据，就先在界面里换一个。开发窗口和 CI 打的包都连不上 BaoStock；只有发布包，和手动要求 `real_server` 的包能连。

## 安装包

`cargo tauri build` 先构建界面，再把安装包写到 `target/release/bundle/`：Windows 上是 NSIS 安装程序（装在当前用户的目录里，不需要管理员权限），Linux 上是 deb。GitHub Actions 在两个系统上都会构建一遍，并测试自动更新。

安装程序的中文和英文提示在 `src-tauri/nsis/`。它们是 Tauri 自带语言文件的副本，只改了两句：装不上 WebView2 时，提示用户连上网络后重新运行安装程序；卸载时的勾选框，说明只删设置和日志，不删行情、策略和回测。升级 Tauri 后，`tools/desktop/ci.py build` 会检查这两个文件是否仍然定义了安装程序用到的每一条提示。

装好的 App 启动时会在后台检查新版本，一直开着的话每天再查一次；有新版本时，页面底部会显示版本号和更新说明。也可以在“关于”里点“检查更新”。安装前一定先问；有后台任务（建库、更新、回测等）在运行时不装，等任务结束后再问一次。有后台任务时关窗口，也会先问要不要停下。

发布：先在仓库根目录的 `CHANGELOG.md` 里写好这一版的更新内容，它会出现在下载页和 App 的更新提示里，没有写就打不出发布包。然后推一个和 `Cargo.toml` 版本一致的 tag（如 `v0.2.0`），`.github/workflows/release.yml` 会用发布密钥签名，建一个草稿 release，检查后手动发布。发布密钥的公钥在 `tauri.conf.json` 的 `plugins.updater.pubkey`，私钥放在仓库的 secrets 里；缺任何一个，发布都会失败。

国内镜像：发布以后，`.github/workflows/mirror.yml` 把安装包、`SHA256SUMS.txt` 和 `latest.json` 复制到 CNB（cnb.cool）上一个公开仓库的 Releases。全部传完、不登录也能下载到一模一样的文件以后，这一版才成为镜像上的“最新版本”。中途断了，在 GitHub 的 Actions 页面用 tag 再运行一次就行，已经传好的不会重传。设置三样东西：CNB 上的仓库要公开，`main` 分支上至少有一次提交；GitHub 仓库的变量 `CNB_REPO`，写 `组织名/仓库名`；secret `CNB_TOKEN`，是 CNB 的访问令牌，只给这个仓库的 `repo-release:rw` 权限。没有设置就不复制，发布照常。

`CNB_REPO` 要在打第一个发布包之前设好：它会写进安装包，App 检查更新时先问镜像，再问 GitHub，哪边连不上、版本旧或者文件不对，都用另一边的。

## 日志

程序崩溃、页面出错和操作失败的原因写在日志里：Windows 是 `%LOCALAPPDATA%\io.github.herrrhesse.wequant\logs\wequant.log`，Linux 是 `~/.local/share/io.github.herrrhesse.wequant/logs/wequant.log`。满 1 MB 换新，只留一份旧的（`wequant.old.log`）。日志不写策略内容，也不会上传；“关于”里能打开它所在的文件夹。

## 第三方许可证

`frontend/public/THIRD-PARTY-LICENSES.md` 列出桌面版用到的所有开源组件及其许可证全文。它随安装包一起安装，在界面底部的“关于”里也能查看。改了依赖以后，先在 `frontend/` 里运行 `npm run build`，再运行 `python tools/desktop/licenses.py`（需要 cargo-about 0.9.3），然后提交更新后的文件。
