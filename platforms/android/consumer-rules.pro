# Rust registers and looks up Activity methods by JVM name and descriptor.
-keep,includedescriptorclasses class dev.xrack.platform.XRackActivity { *; }
-keep class dev.xrack.platform.XRackActivity$* { *; }
-keepclassmembers class dev.xrack.platform.XRackPowerMonitor {
    void close();
}
-keepclassmembers class dev.xrack.platform.XRackMotionMonitor {
    void close();
}
-keepclasseswithmembernames class dev.xrack.platform.XRackSurfaceView { native <methods>; }
-keepclasseswithmembernames class dev.xrack.platform.XRackStateStore { native <methods>; }
-keepclasseswithmembernames class dev.xrack.platform.XRackStateWriter { native <methods>; }
-keep class dev.xrack.platform.XRackStateWriter$Completion {
    void finish(int, java.lang.String);
}
-keepclasseswithmembernames class dev.xrack.platform.XRackBrowserAuthorizationNative { native <methods>; }
-keepclasseswithmembernames class dev.xrack.platform.XRackVoiceNative { native <methods>; }
-keepclasseswithmembernames class dev.xrack.platform.XRackServices { native <methods>; }
-keepclassmembers class dev.xrack.platform.XRackSurfaceView {
    void updateAccessibility(long, int, int[], float[], java.lang.String[]);
}
-keep class dev.xrack.platform.XRackEditorState {
    <init>(long, java.lang.String, int, int, int, boolean, int, int, int, int, float, float, float);
}
-keep class dev.xrack.platform.XRackDialogRequest {
    <init>(long, int, java.lang.String, java.lang.String, java.lang.String, java.lang.String[], java.lang.String, java.lang.String);
}
-keep class dev.xrack.platform.XRackAutofillField {
    <init>(int, int, int, boolean, float, float, float, float, java.lang.String);
}
-keep interface dev.xrack.platform.XRackHostCallback {
    java.lang.Object dispatch(java.lang.Object[]);
}
-keepclassmembers class * implements dev.xrack.platform.XRackHostCallback {
    java.lang.Object dispatch(java.lang.Object[]);
}
-keep class dev.xrack.platform.XRackPoint2D {
    <init>(double,double);
    double getX();
    double getY();
}
-keep class dev.xrack.platform.XRackPoint3D {
    <init>(double,double,double);
    double getX();
    double getY();
    double getZ();
}
-keep class dev.xrack.platform.XRackNativeLength {
    <init>(double);
    double getPixels();
}
-keep class dev.xrack.platform.XRackNativeColor {
    <init>(int);
    int getRgba();
}
-keep class dev.xrack.platform.XRackNativeColorScheme {
    <init>(int);
    int getCode();
}
-keep class dev.xrack.platform.XRackNativeDate {
    <init>(int, int, int);
    int getYear();
    int getMonth();
    int getDay();
}
-keep class dev.xrack.platform.XRackNativeTime {
    <init>(int, int, int);
    int getHour();
    int getMinute();
    int getSecond();
}
-keep class dev.xrack.platform.XRackNativeRecord {
    <init>(java.lang.String, java.lang.String[], java.lang.Object[]);
    java.lang.String getType();
    java.lang.String[] getNames();
    java.lang.Object[] getValues();
}
-keep class dev.xrack.platform.XRackNativeList {
    <init>(java.lang.String, java.lang.Object[]);
    java.lang.String getType();
    java.lang.Object[] getValues();
}
-keep class dev.xrack.platform.XRackTextMenu {
    <init>(long, int, float, float, float, float);
}
-keep class dev.xrack.platform.XRackClipboardRequest {
    <init>(long, java.lang.String);
}
-keepclassmembers class dev.xrack.platform.XRackOpenedDocuments {
    void close();
}
-keep class dev.xrack.platform.XRackAudioFocus {
    static long acquire(android.content.Context);
    static long acquireVoice(android.content.Context);
    static void release(long);
    static native void audioInterrupted();
}
