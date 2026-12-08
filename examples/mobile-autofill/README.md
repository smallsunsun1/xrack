# 移动端自动填充示例

这个独立应用使用 `mobile_main!` 打开 [登录表单](../../bindings/mobile/consumer/consumer.xr)。表单声明了账号、密码和验证码的用途。账号使用邮箱键盘，密码使用遮罩，验证码只接受数字。

```sh
bazel build --config=android //examples/mobile-autofill:android_app
bazel run //bazel:adb -- install -r bazel-bin/examples/mobile-autofill/android_app.apk
bazel run //bazel:adb -- shell am start -n dev.xrack.mobile_autofill/dev.xrack.platform.XRackActivity
```

在启用了 Autofill 服务的设备或模拟器上点击账号输入框，从系统建议中选取一条记录。XRack 会把收到的字段值写入表单并运行各字段的 `edited` 回调。系统建议取决于当前配置的服务与记录。

`//examples/mobile-autofill:android_contact` 和 `//examples/mobile-autofill:ios_contact` 使用同一份收货表单。点 **Enter shipping details**，可以把焦点放进收件人字段。表单覆盖姓名、邮箱、电话、地址两行、城市、省州、区县、邮编和国家。

```xr
LineEdit {
    accessible-name: "Postal code";
    input-purpose: postal-code;
}
```

表单示例保留通用文本键盘，支持包含字母的邮编。只接收数字邮编的应用也可设置 `input-type: number`。嵌入式 Android 示例可加 `--ez xrack-contact-autofill true`，Swift 消费示例可加 `--contact-autofill`。[完整字段列表](../../docs/controls.md#文字和输入)

自动化回归在专用 Android 模拟器上使用测试 Autofill 服务。选择 **Fill XRack test form** 后，表单会显示 **Autofill complete**。将下面的序列号换成测试模拟器的编号。

```sh
bazel build --config=android --config=mobile-sdk \
  //examples/mobile-autofill:android_app //bindings/mobile/consumer:android_sdk_consumer

bazel test //bindings/mobile/consumer:embedded_android_ui_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$PWD/bazel-bin/bindings/mobile/consumer/android_sdk_consumer.apk" \
  --test_arg="--autofill-standalone-apk=$PWD/bazel-bin/examples/mobile-autofill/android_app.apk"
```

收货表单的自动化回归用 `--test_arg=--contact-autofill` 测试嵌入式视图，用 `--test_arg=--contact-autofill-standalone-apk=<android_contact.apk 路径>` 测试独立应用。可同时传入两项。iOS 独立应用通过 `//examples/mobile-autofill:ios_contact_autofill_test` 检查 UIKit 收到的内容类型。
