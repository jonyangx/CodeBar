package io.codebar.android

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.webkit.ConsoleMessage
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.view.View
import android.view.inputmethod.InputMethodManager
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebChromeClient
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.isVisible
import androidx.core.widget.doAfterTextChanged
import com.google.android.material.button.MaterialButton
import com.google.android.material.textfield.TextInputEditText
import com.google.android.material.textfield.TextInputLayout
import java.io.ByteArrayInputStream
import java.net.Inet4Address

class MainActivity : AppCompatActivity() {
    private lateinit var preferences: CodeBarPreferences
    private lateinit var controls: View
    private lateinit var dashboard: View
    private lateinit var settings: View
    private lateinit var webFrame: FrameLayout
    private lateinit var dashboardError: View
    private lateinit var portField: TextInputLayout
    private lateinit var portInput: TextInputEditText
    private lateinit var receiverState: TextView
    private lateinit var toggleReceiver: MaterialButton
    private lateinit var dashboardButton: MaterialButton
    private lateinit var settingsButton: View
    private lateinit var lanPanel: View
    private lateinit var lanOffline: View
    private lateinit var hookUrls: LinearLayout
    private var restoreDashboard = false
    private var settingsOverDashboard = false
    private var webView: WebView? = null
    private var dashboardSession: CodeBarSession? = null
    private var networkCallbackRegistered = false
    private var displayedHookBases = emptyList<String>()
    private val lanAddresses = mutableMapOf<Network, List<String>>()
    private val networkManager by lazy { getSystemService(ConnectivityManager::class.java) }
    private val networkCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
            val addresses = linkProperties.linkAddresses.map { it.address }.filterIsInstance<Inet4Address>()
                .filterNot { it.isLinkLocalAddress || it.isLoopbackAddress || it.isAnyLocalAddress }
                .mapNotNull { it.hostAddress }
            runOnUiThread {
                if (!networkCallbackRegistered) return@runOnUiThread
                lanAddresses[network] = addresses
                renderLan(runningSession())
            }
        }

        override fun onLost(network: Network) {
            runOnUiThread {
                if (!networkCallbackRegistered) return@runOnUiThread
                lanAddresses.remove(network)
                renderLan(runningSession())
            }
        }
    }
    private val notificationsPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { }
    private val dashboardBack = object : OnBackPressedCallback(false) {
        override fun handleOnBackPressed() {
            val view = webView
            if (view == null) {
                closeDashboard()
                return
            }
            view.evaluateJavascript("window.codebarAndroidBack?.() ?? false") { handled ->
                if (webView === view && handled != "true") closeDashboard()
            }
        }
    }
    private val settingsBack = object : OnBackPressedCallback(false) {
        override fun handleOnBackPressed() {
            closeSettings()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        setContentView(R.layout.activity_main)
        ViewCompat.setOnApplyWindowInsetsListener(findViewById(R.id.root)) { view, insets ->
            val padding = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime(),
            )
            view.setPadding(padding.left, padding.top, padding.right, padding.bottom)
            insets
        }
        preferences = CodeBarPreferences(this)
        controls = findViewById(R.id.controls)
        dashboard = findViewById(R.id.dashboard)
        settings = findViewById(R.id.settings)
        webFrame = findViewById(R.id.web_frame)
        dashboardError = findViewById(R.id.dashboard_error)
        portField = findViewById(R.id.port_field)
        portInput = findViewById(R.id.port)
        receiverState = findViewById(R.id.receiver_state)
        toggleReceiver = findViewById(R.id.toggle_receiver)
        dashboardButton = findViewById(R.id.open_dashboard)
        settingsButton = findViewById(R.id.settings_button)
        lanPanel = findViewById(R.id.lan_panel)
        lanOffline = findViewById(R.id.lan_offline)
        hookUrls = findViewById(R.id.hook_urls)

        portInput.setText(preferences.port.toString())
        portInput.doAfterTextChanged { text ->
            portField.error = null
            parsePort(text.toString())?.let { preferences.port = it }
        }
        toggleReceiver.setOnClickListener { toggleReceiver() }
        dashboardButton.setOnClickListener { runningSession()?.let(::showDashboard) }
        settingsButton.setOnClickListener { openSettings() }
        findViewById<View>(R.id.settings_back).setOnClickListener { closeSettings() }
        onBackPressedDispatcher.addCallback(this, dashboardBack)
        onBackPressedDispatcher.addCallback(this, settingsBack)
        restoreDashboard = savedInstanceState?.getBoolean(SHOW_DASHBOARD) == true
        if (savedInstanceState?.getBoolean(SHOW_SETTINGS) == true) openSettings()
        CodeBarService.state.observe(this, ::renderState)
    }

    override fun onStart() {
        super.onStart()
        val lanNetworks = NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET)
            .build()
        networkManager.registerNetworkCallback(lanNetworks, networkCallback)
        networkCallbackRegistered = true
        renderLan(runningSession())
    }

    override fun onPause() {
        webView?.onPause()
        super.onPause()
    }

    override fun onResume() {
        super.onResume()
        webView?.onResume()
    }

    override fun onStop() {
        if (networkCallbackRegistered) {
            networkManager.unregisterNetworkCallback(networkCallback)
            networkCallbackRegistered = false
            lanAddresses.clear()
        }
        super.onStop()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putBoolean(SHOW_DASHBOARD, dashboard.isVisible)
        outState.putBoolean(SHOW_SETTINGS, settings.isVisible)
        super.onSaveInstanceState(outState)
    }

    override fun onDestroy() {
        destroyWebView()
        super.onDestroy()
    }

    private fun toggleReceiver() {
        val state = CodeBarService.state.value
        try {
            when (state) {
                is ReceiverState.Running -> CodeBarService.stop(this)
                is ReceiverState.Failed -> if (state.session == null) startReceiver() else CodeBarService.stop(this)
                ReceiverState.Stopped -> startReceiver()
                else -> Unit
            }
        } catch (error: RuntimeException) {
            receiverState.setText(if (state is ReceiverState.Running || (state is ReceiverState.Failed && state.session != null)) {
                R.string.stop_failed
            } else {
                R.string.start_failed
            })
        }
    }

    private fun startReceiver() {
        val port = parsePort(portInput.text.toString())
        if (port == null) {
            openSettings()
            portField.error = getString(R.string.invalid_port)
            portInput.requestFocus()
            return
        }
        preferences.port = port
        getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(portInput.windowToken, 0)
        portInput.clearFocus()
        CodeBarService.start(this, port)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            notificationsPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    private fun renderState(state: ReceiverState) {
        val session = (state as? ReceiverState.Running)?.session
        val failedStop = state is ReceiverState.Failed && state.session != null
        val canStart = state is ReceiverState.Stopped || (state is ReceiverState.Failed && !failedStop)
        val canStop = session != null || failedStop
        receiverState.text = when (state) {
            ReceiverState.Stopped -> getString(R.string.state_off)
            ReceiverState.Starting -> getString(R.string.state_starting)
            is ReceiverState.Running -> getString(R.string.state_running, state.session.hookPort)
            ReceiverState.Stopping -> getString(R.string.state_stopping)
            is ReceiverState.Failed -> state.message
        }
        portField.isEnabled = canStart
        toggleReceiver.isEnabled = canStart || canStop
        toggleReceiver.setText(if (canStop || state is ReceiverState.Stopping) R.string.stop_service else R.string.start_service)
        dashboardButton.isEnabled = session != null
        renderLan(session)
        if (session == null) {
            closeDashboard()
        } else if (restoreDashboard) {
            showDashboard(session)
        }
        restoreDashboard = false
    }

    private fun runningSession() = (CodeBarService.state.value as? ReceiverState.Running)?.session

    private fun renderLan(session: CodeBarSession?) {
        lanPanel.isVisible = session != null
        val bases = if (session == null) emptyList() else lanAddresses.values.flatten().distinct().sorted()
            .map { "http://$it:${session.hookPort}" }
        lanOffline.isVisible = session != null && bases.isEmpty()
        if (bases == displayedHookBases) return
        displayedHookBases = bases
        hookUrls.removeAllViews()
        for (base in bases) {
            addHookUrl("$base/hook/claude", R.string.copy_claude)
            addHookUrl("$base/hook/pi", R.string.copy_pi)
        }
    }

    private fun addHookUrl(url: String, label: Int) {
        val button = MaterialButton(this, null, com.google.android.material.R.attr.materialButtonOutlinedStyle)
        button.text = url
        button.contentDescription = "${getString(label)}: $url"
        button.setOnClickListener { copy(getString(label), url) }
        hookUrls.addView(button, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT))
    }

    private fun copy(label: String, value: String) {
        getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(label, value))
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            Toast.makeText(this, R.string.copied, Toast.LENGTH_SHORT).show()
        }
    }

    @Suppress("SetJavaScriptEnabled")
    private fun showDashboard(session: CodeBarSession) {
        if (dashboard.isVisible) return
        dashboardSession = session
        controls.isVisible = false
        dashboard.isVisible = true
        dashboardBack.isEnabled = true
        dashboardError.isVisible = false
        val url = loopbackUrl(session.uiPort)
        val view = WebView(this)
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            mixedContentMode = android.webkit.WebSettings.MIXED_CONTENT_NEVER_ALLOW
        }
        view.webChromeClient = object : WebChromeClient() {
            // 转发页面 console 到 logcat（tag=CodeBarWeb），远程排障不再盲猜
            override fun onConsoleMessage(message: ConsoleMessage): Boolean {
                Log.d(
                    "CodeBarWeb",
                    "[${message.messageLevel()}] ${message.sourceId()}:${message.lineNumber()} ${message.message()}",
                )
                return true
            }
        }
        view.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
                !isDashboardUrl(request.url, session.uiPort)

            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                if (isDashboardUrl(request.url, session.uiPort)) return null
                return WebResourceResponse("text/plain", "UTF-8", 403, "Forbidden", emptyMap(), ByteArrayInputStream(byteArrayOf()))
            }

            override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                if (request.isForMainFrame) dashboardFailed(view)
            }

            override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, response: WebResourceResponse) {
                if (request.isForMainFrame) dashboardFailed(view)
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                dashboardFailed(view)
                return true
            }
        }
        webView = view
        view.addJavascriptInterface(ShellBridge(), "codebarAndroid")
        webFrame.addView(view, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
        view.loadUrl(url)
    }

    // 控制台页面通过 window.codebarAndroid 调用宿主能力。
    // WebView 导航被限定在服务的回环地址上，只有自渲染的控制台能触达该桥接。
    private inner class ShellBridge {
        @JavascriptInterface
        fun openSettings() {
            runOnUiThread { this@MainActivity.openSettings() }
        }

        @JavascriptInterface
        fun backToControls() {
            runOnUiThread { this@MainActivity.closeDashboard() }
        }
    }

    private fun dashboardFailed(view: WebView) {
        if (webView !== view) return
        destroyWebView()
        dashboardError.isVisible = true
    }

    private fun openSettings() {
        if (settings.isVisible) return
        settingsOverDashboard = dashboard.isVisible
        controls.isVisible = false
        settings.isVisible = true
        settingsBack.isEnabled = true
    }

    private fun closeSettings() {
        if (!settings.isVisible) return
        settings.isVisible = false
        settingsBack.isEnabled = false
        // 从控制台进入时仅收起设置页，保活其下的控制台；否则回到主控制页。
        if (!settingsOverDashboard) controls.isVisible = true
        settingsOverDashboard = false
    }

    private fun closeDashboard() {
        if (!dashboard.isVisible) return
        destroyWebView()
        dashboardSession = null
        dashboardBack.isEnabled = false
        dashboard.isVisible = false
        settingsOverDashboard = false
        controls.isVisible = true
    }

    private fun destroyWebView() {
        val view = webView ?: return
        webView = null
        webFrame.removeView(view)
        view.destroy()
    }

    companion object {
        private const val LOOPBACK_HOST = "127.0.0.1"
        private const val SHOW_DASHBOARD = "show_dashboard"
        private const val SHOW_SETTINGS = "show_settings"

        private fun loopbackUrl(port: Int) = "http://$LOOPBACK_HOST:$port/"

        private fun isDashboardUrl(url: Uri, port: Int): Boolean =
            url.scheme == "http" && url.host == LOOPBACK_HOST && url.port == port && url.userInfo == null
    }
}
