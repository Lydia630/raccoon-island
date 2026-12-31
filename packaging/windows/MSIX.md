# Windows 通知读取与 MSIX 打包

Windows 要求读取其他应用通知的程序声明 `userNotificationListener`，并由用户授予访问权限。此清单还为桌面进程和现有媒体控制功能声明了 `runFullTrust` 和 `globalMediaControl`。打包不会授予读取权限。请从开始菜单启动注册后的应用，在应用设置中主动开启通知读取。

## 制作发行包

在 x64 Windows 上安装稳定版 Rust（MSVC）、Visual Studio C++ 构建工具及含 MakeAppx 的 Windows 10/11 SDK。从仓库根目录运行 PowerShell。示例使用当前用户证书存储中已有的代码签名证书，构建命令本身不签名、不安装证书、不注册应用。

```powershell
$thumbprint = Read-Host '代码签名证书指纹'
$cert = Get-Item "Cert:\CurrentUser\My\$thumbprint"
$package = .\packaging\windows\build-msix.ps1 -Publisher $cert.Subject |
    Where-Object Algorithm -eq 'SHA256'
```

输出为 `target/Raccoon-Island-<版本>-x64-unsigned.msix`。可以将未签名包交给外部签名服务，也可以在已配置 Windows SDK 的开发者 PowerShell 中使用 SignTool 对副本签名。签名证书的主题必须与打包时的 Publisher 完全一致。目标机器需要信任签名链。

```powershell
$signed = $package.Path -replace '-unsigned\.msix$', '.msix'
Copy-Item -LiteralPath $package.Path -Destination $signed
signtool sign /fd SHA256 /sha1 $thumbprint $signed
signtool verify /pa /v $signed
```

验证通过后可安装签名包。若需要重签或从本地开发布局改为正式分发，请注意发布者变化会改变包的身份，系统可能需要重新授权。

## 本地开发调试

已启用 Windows 开发者模式的机器可以注册展开目录。目录必须为空或尚未创建，注册期间请勿移动或删除目录。请先退出已经运行的独立 EXE 或 MSI 版，避免单实例互斥锁阻止应用启动。

```powershell
.\packaging\windows\build-msix.ps1 -Layout .\target\dev-layout
Add-AppxPackage -Register (Resolve-Path .\target\dev-layout\AppxManifest.xml).Path
```

第二条命令会为当前用户注册应用。脚本不会自动执行这一步。若已通过 `cargo build --release --locked` 生成最新 x64 版本，可加 `-NoBuild` 直接复用 `target/release/raccoon-island.exe`。

从开始菜单打开「小浣熊灵动岛」，在应用内请求授权。若此前拒绝授权，请在 Windows 隐私设置的「通知」页面检查通知访问权限。测试可用不含敏感内容的新通知，确认关闭监听后不再接收。Windows 桌面会对部分打包应用数据进行重定向，切换安装方式前请备份设置与工作台记录。

参考 [Microsoft 通知侦听器文档](https://learn.microsoft.com/windows/apps/develop/notifications/app-notifications/notification-listener) 和 [SignTool 签名指南](https://learn.microsoft.com/windows/msix/package/sign-app-package-using-signtool)。
