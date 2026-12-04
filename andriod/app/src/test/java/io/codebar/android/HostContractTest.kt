package io.codebar.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.lang.reflect.Modifier
import java.util.Base64

class HostContractTest {
    @Test
    fun `port is valid only within the TCP port range`() {
        assertEquals(17527, DEFAULT_PORT)
        assertEquals(1, parsePort("1"))
        assertEquals(65535, parsePort("65535"))
        assertNull(parsePort("0"))
        assertNull(parsePort("65536"))
        assertNull(parsePort(""))
        assertNull(parsePort("abc"))
    }

    @Test
    fun `tokens carry 32 random bytes in URL-safe base64`() {
        val hookToken = newToken()
        val uiToken = newToken()
        assertEquals(32, Base64.getUrlDecoder().decode(hookToken).size)
        assertEquals(32, Base64.getUrlDecoder().decode(uiToken).size)
        assertNotEquals(hookToken, uiToken)
    }

    @Test
    fun `JNI lifecycle methods are static native methods`() {
        val nativeClass = Class.forName("io.codebar.android.NativeCodeBar", false, javaClass.classLoader)
        val start = nativeClass.getMethod("nativeStart", Int::class.javaPrimitiveType, String::class.java, String::class.java)
        val stop = nativeClass.getMethod("nativeStop")
        for (method in listOf(start, stop)) {
            assertTrue(Modifier.isNative(method.modifiers))
            assertTrue(Modifier.isStatic(method.modifiers))
            assertEquals(String::class.java, method.returnType)
        }
    }
}
