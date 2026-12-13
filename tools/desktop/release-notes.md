WeQuant 微框 $version

## 下载

| 系统 | 文件 | 大小 |
|---|---|---|
$files

- **Windows 10 / 11（64 位）**：下载 `$exe`，双击安装。程序装在当前用户自己的目录里，不需要管理员权限。电脑上没有 WebView2 时，安装程序会联网下载并安装它，所以第一次安装时要联网。
- **Linux（64 位；Ubuntu 22.04 及以后、Debian 12 及以后）**：下载 `$deb`，在下载目录里运行 `sudo apt install ./$deb`。

## 安装包没有代码签名

安装包没有做 Windows 代码签名（没有 Authenticode 证书）。第一次运行安装程序时，Windows 可能会显示“Windows 已保护你的电脑”。这时先点“更多信息”，再点“仍要运行”。

App 的自动更新另有一套签名：每个更新包都带签名，App 只安装签名对得上的更新。

想确认下载的文件没有被改动，可以和下面的 SHA-256 对照：

- Windows（PowerShell）：`Get-FileHash .\$exe -Algorithm SHA256`
- Linux：把 `SHA256SUMS.txt` 也下载到同一个目录，然后运行 `sha256sum -c SHA256SUMS.txt --ignore-missing`

## SHA-256

```
$sums
```
