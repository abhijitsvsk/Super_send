# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile

# Keep Tauri 2 Android plugin classes, @Command / callback methods, and @InvokeArg models under R8 full mode.
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod
-keep @app.tauri.annotation.TauriPlugin class * {
    public <init>(android.app.Activity);
    @app.tauri.annotation.Command *;
    @app.tauri.annotation.PermissionCallback *;
    @app.tauri.annotation.ActivityCallback *;
    public void load(android.webkit.WebView);
    public void onNewIntent(android.content.Intent);
}
-keep @app.tauri.annotation.InvokeArg class * {
    *;
}
-keep class dev.localinbox.app.LocalInboxPlugin { *; }
-keep class dev.localinbox.app.IdentityKeyArgs { *; }
-keep class dev.localinbox.app.TransferStateArgs { *; }
-keep class dev.localinbox.app.StageUriArgs { *; }
-keep class dev.localinbox.app.InstallApkArgs { *; }
-keep class dev.localinbox.app.OpenSavedUriArgs { *; }
-keep class dev.localinbox.app.PickSaveDirArgs { *; }
-keep class dev.localinbox.app.ReleaseSaveDirArgs { *; }
-keep class dev.localinbox.app.ExportToTreeUriArgs { *; }
-keep class dev.localinbox.app.ExportJsonArgs { *; }
-keep class dev.localinbox.app.BackgroundListenArgs { *; }
-keep class dev.localinbox.app.NotifyMessageArgs { *; }
-keep class dev.localinbox.app.ChargingSyncArgs { *; }
-keep class dev.localinbox.app.TransferForegroundService { *; }
-keep class dev.localinbox.app.ChargingSyncJobService { *; }
-keep class dev.localinbox.app.UpdateInstallReceiver { *; }

# Keep barcode-scanner plugin, ML Kit & CameraX classes under R8 full mode.
-keep class app.tauri.barcodescanner.** { *; }
-keep class com.google.mlkit.** { *; }
-keep class com.google.android.gms.** { *; }
-keep class androidx.camera.** { *; }
-dontwarn androidx.camera.**
-dontwarn com.google.mlkit.**
-keepclasseswithmembernames class * {
    native <methods>;
}