# XRack 移动文档接收

这个应用注册 `.xrnote` 文档类型。用户从系统「打开方式」交付文档后，应用显示收到的内容和成功批次数。示例接收 UTF-8 文本，每批最多 4 KiB。Android 也可在系统分享面板接收单个或多个文档。

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-documents:android_app //examples/mobile-documents:sender \
  //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-documents && pwd -P)/android_app.apk"
sender="$(cd bazel-bin/examples/mobile-documents && pwd -P)/sender.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-documents:android_documents_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--sender-apk=$sender" --test_arg="--embedded-apk=$sdk_apk"
```

发送端通过只读 `ContentProvider` 授权测试文件。回归覆盖冷启动打开、应用运行中接收两份同名文件，以及第二份超限时保留上一批结果。

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-documents:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

安装应用后，从「文件」打开一份短的 `.xrnote` 文档。可使用与当前代码同版本的本地 SDK 生成验证应用。运行前把上面的独立应用安装到同一个模拟器。

```sh
python3 bindings/mobile/verification/make_ios_consumer.py --document-handoff \
  --out /tmp/xrack-document-consumer --local-package /path/to/XRackMobile --version X.Y.Z
```

Xcode 的 `XRackConsumer` scheme 验证其他应用通过系统菜单交付文档。默认消费项目的 `testDocumentSDKImportsBatchAndRejectsOverflow` 验证 Swift SDK 的批次复制与错误处理。

[Rust 接收接口](../../docs/desktop.md#移动端接收文档) · [嵌入 SDK 接口](../../docs/mobile-sdk.md#接收外部文档)
