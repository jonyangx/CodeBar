package io.codebar.android

import android.content.Context

internal const val DEFAULT_PORT = 17527

internal fun parsePort(value: String): Int? =
    value.trim().toIntOrNull()?.takeIf { it in 1..65535 }

internal class CodeBarPreferences(context: Context) {
    private val preferences = context.getSharedPreferences("codebar", Context.MODE_PRIVATE)

    var port: Int
        get() = preferences.getInt("port", DEFAULT_PORT).takeIf { it in 1..65535 } ?: DEFAULT_PORT
        set(value) {
            if (value != port) preferences.edit().putInt("port", value).apply()
        }
}
