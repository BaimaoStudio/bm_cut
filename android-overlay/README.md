# 随手台顶部悬浮测试 · 0.1.0

针对小米 Pad 8 Pro 的独立安卓验证版。目标是验证顶部入口、展开收起，以及切换应用后的可用性。包名为 `com.bmcut.shelf.overlaytest`，使用 Java 与 Android 原生 View / WindowManager；未接入桌面版的数据、共享空间或剪贴板。

## 安装与试用

1. 将 `deliverables/android-overlay/随手台-悬浮测试-0.1.0.apk` 传到平板并安装。
2. 打开“随手台悬浮测试”，点击“允许悬浮显示”。在系统列表中找到本应用，开启“显示在其他应用上方”，再返回应用。
3. 点击“开启顶部悬浮条”。允许通知后，可从通知栏随时停止；即使未允许通知，也能在应用或面板中停止。
4. 点击顶部的“随手台”横条展开。点击“收起”、面板外，或在面板标题处向上滑动，都可收起；在横条上向下滑动也可展开。
5. 切换到浏览器、聊天软件等普通应用，再打开面板并点击“点按测试”，检查计数是否增加。检查底下的应用是否仍能正常点击、滚动。
6. 试一下横竖屏旋转、锁屏后解锁，以及隔几分钟再展开。结束后点“停止悬浮”，横条和通知都应消失。

系统状态栏、键盘和主动禁止悬浮的敏感页面有自己的层级和限制，不将这些页面上的隐藏视为普通应用切换失败。小米系统如果回收后台进程，可检查该应用的悬浮权限和后台省电设置；具体菜单随系统版本变化。这个测试版没有开机自动启动，重启或强行停止后需要重新打开并开启。

本地 Android 16 模拟器测试记录在 `test-results/android-overlay/results.json`，截图在同目录。模拟器结果不能代替小米 Pad 8 Pro 的后台管理和触控实测。

## 实现边界

- 原生 `TYPE_APPLICATION_OVERLAY`，收起时窗口为 132 × 48 dp 的触摸区域，视觉胶囊略小；展开面板宽度最多 560 dp，并适应屏幕方向。
- 两种状态都不抢占底层应用的输入焦点；点击面板外时收起，窗口没有全屏透明遮罩。
- 用户从前台开启 `specialUse` 前台服务，显示低优先级运行通知，支持通知中的收起、停止操作。
- 锁屏时移除悬浮窗，解锁时恢复为横条；撤销悬浮权限时停止服务。
- Android 8.0 及以上可安装，target / compile SDK 36。APK 不含原生动态库，可在 ARM64 平板和 x86_64 模拟器上使用。
- APK 使用开发机的 Android debug 签名，适用于此次私用测试。不是完整的随手台安卓版本。
- 不申请联网、存储、剪贴板监听或无障碍权限。`test-support/window-probe` 是仅安装在隔离模拟器中的自动化辅助包，不打入交付 APK。

## 构建

需要 JDK 17、Android SDK Platform 36、Android Build Tools 35 或更高。设置 `JAVA_HOME` 和 `ANDROID_SDK_ROOT`（或 `ANDROID_HOME`）。Gradle Wrapper 固定为 8.13，Android Gradle Plugin 为 8.11.0。

从仓库根目录运行：

```powershell
.\scripts\build-android-overlay.ps1
# 依赖已缓存时：
.\scripts\build-android-overlay.ps1 -Offline
```

脚本先构建和运行 Android Lint，再验证 APK 签名，最后复制到 `deliverables/android-overlay/` 并写入 SHA-256。

## 模拟器回归

使用专用、可清理的 Android 16 Google APIs 平板模拟器。测试脚本会清空测试版应用数据、切换方向/字体、授予与撤销权限，不要指向日常使用的模拟器。

```powershell
cd android-overlay
.\gradlew.bat --offline :app:assembleDebug :app:lintDebug :probe:assembleDebug
cd ..
node scripts/android-overlay-smoke.mjs emulator-5586
```

辅助包使用 Android UiAutomation 读取所有交互窗口，因为常规 `uiautomator dump` 只返回焦点窗口，无法检查刻意不抢焦点的顶部悬浮窗。测试通过真实系统授权页面、点击与手势来验证行为，并保存交付 APK 的 SHA-256。

## 后续接入

此目录用于先验证安卓平台交互。后续可将 `OverlayService` 的窗口生命周期、权限和通知部分接成 Tauri 移动插件，再替换验证面板内容，接入现有数据与共享空间。
