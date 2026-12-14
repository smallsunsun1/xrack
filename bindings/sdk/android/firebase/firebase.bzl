"""Optional Firebase Messaging integration. The application selects its own Firebase BOM."""

load("@rules_kotlin//kotlin:android.bzl", "kt_android_library")

def xrack_firebase_adapter(name, sdk, messaging, coroutines, visibility = None):
    """Compile the service against the Android application's dependency graph.

    Args:
      name: Android library target name.
      sdk: XRack Android SDK label.
      messaging: Firebase Messaging label with its transitive Android dependencies.
      coroutines: kotlinx-coroutines-core-jvm label.
      visibility: Target visibility.
    """
    kt_android_library(
        name = name,
        srcs = [Label("//platforms/android:firebase/XRackFirebaseMessagingService.kt")],
        custom_package = "dev.xrack.platform.firebase",
        target_compatible_with = ["@platforms//os:android"],
        visibility = visibility,
        deps = [sdk, messaging, coroutines],
    )
