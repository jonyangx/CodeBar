package io.codebar.android

object NativeCodeBar {
    init {
        System.loadLibrary("codebar_android")
    }

    @JvmStatic
    external fun nativeStart(port: Int, hookToken: String, uiToken: String): String

    @JvmStatic
    external fun nativeStop(): String
}
