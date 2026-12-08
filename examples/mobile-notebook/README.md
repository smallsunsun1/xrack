# XRack Notebook

阅读时点 **Keep screen awake** 发起常亮请求，点 **Allow screen sleep** 释放它。应用在前台活跃期间保持屏幕常亮，退到后台或关闭窗口时恢复系统的息屏行为。

在编辑器写一段笔记，点 **Save draft**。看到 **Draft saved** 后关闭并重新启动应用，笔记会从应用私有存储恢复。清空编辑器再保存可以清空已保存的笔记。

**Export copy** 把当前编辑内容作为 `note.txt` 交给系统文件面板。Android 可以修改文件名，iOS 可以选保存目录。导出和取消都保留原稿及其保存状态。示例用 `spawn_local` 等待工作线程写出待导出的文件，再由 `.xr` 中 `mode: save-file` 的 `FileDialog` 接管文件面板和结果回调。[Notebook 界面](notebook.xr) · [FileDialog 导出配置](../../docs/controls.md#原生对话框)

`Desktop::application_data_dir()` 保存原稿，`Desktop::application_cache_dir()` 暂存导出文件。每次导出创建唯一的临时目录，系统面板结束后释放。缓存被清除后，下一次导出会重新创建所需目录。[移动应用开发](../../docs/mobile.md)

## Android

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-notebook:android_notebook
apk="$(cd bazel-bin/examples/mobile-notebook && pwd -P)/android_notebook.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_notebook/dev.xrack.platform.XRackActivity
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-notebook:ios_notebook \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

`bazel test //examples/mobile-notebook:notebook_test` 验证缓存清除后原稿可恢复，并对照 Rust AOT 和 MLIR 解释器的编辑、保存和导出行为。
