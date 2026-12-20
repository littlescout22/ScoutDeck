package ru.littlescout.unimusic

import android.app.Activity
import android.app.Dialog
import android.content.ComponentName
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import androidx.webkit.ProxyConfig
import androidx.webkit.ProxyController
import androidx.webkit.WebViewFeature
import java.util.concurrent.Executor
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.google.common.util.concurrent.MoreExecutors

@InvokeArg
class LoadArgs {
    lateinit var url: String
    var proxy: String? = null
    var userAgent: String? = null
}

@InvokeArg
class PauseArgs {
    var paused: Boolean = false
}

@InvokeArg
class SeekArgs {
    var position: Double = 0.0
}

@InvokeArg
class VolumeArgs {
    var volume: Double = 85.0
}

@InvokeArg
class EqArgs {
    var bands: List<Double> = emptyList()
    var normalize: Boolean = false
}

@InvokeArg
class MetadataArgs {
    var title: String = ""
    var artist: String = ""
    var coverUrl: String? = null
}

@InvokeArg
class OpenUrlArgs {
    lateinit var url: String
}

@InvokeArg
class AuthWebArgs {
    lateinit var mode: String
    var proxyPort: Int = 0
}

@InvokeArg
class ResolveYtArgs {
    lateinit var videoId: String
}

private object YtResolveState {
    @Volatile var inProgress: Boolean = false
    @Volatile var generation: Int = 0
    @Volatile var streamUrl: String? = null
    @Volatile var userAgent: String? = null
    @Volatile var error: String? = null
    @Volatile var activeWebView: WebView? = null

    fun reset(): Int {
        generation += 1
        inProgress = true
        streamUrl = null
        userAgent = null
        error = null
        return generation
    }
}

private object AuthState {
    @Volatile var inProgress: Boolean = false
    @Volatile var authType: String? = null
    @Volatile var token: String? = null
    @Volatile var cookie: String? = null
    @Volatile var sapisid: String? = null
    @Volatile var error: String? = null
    @Volatile var activeDialog: Dialog? = null

    fun reset(mode: String) {
        inProgress = true
        authType = mode
        token = null
        cookie = null
        sapisid = null
        error = null
    }
}

@TauriPlugin
class AudioPlugin(private val activity: Activity) : Plugin(activity) {
    private var controllerStarted = false
    private var ytPlayerWebView: WebView? = null
    private var ytPlayerGen: Int = 0
    private var ytPlayerPausedDesired: Boolean = false
    private var ytPollScheduled: Boolean = false

    private val ytPollRunnable = object : Runnable {
        override fun run() {
            if (!AudioBridge.externalWebViewMode || ytPlayerWebView == null) {
                ytPollScheduled = false
                return
            }
            val wv = ytPlayerWebView ?: return
            val vol = AudioBridge.currentVolume.coerceIn(0f, 1f)
            val wantPause = ytPlayerPausedDesired
            val js = "(function(){var v=document.querySelector('video,audio');if(!v)return '[]';v.muted=false;v.volume=$vol;if(!$wantPause&&v.paused&&!v.ended&&v.readyState>=2){v.play().catch(function(){});}return JSON.stringify([v.currentTime||0,isFinite(v.duration)?v.duration:0,!!v.paused,!!v.ended,v.readyState||0]);})();"
            wv.evaluateJavascript(js) { raw ->
                if (!AudioBridge.externalWebViewMode) return@evaluateJavascript
                runCatching {
                    val clean = raw?.trim()?.removeSurrounding("\"")?.replace("\\\"", "\"") ?: "[]"
                    if (clean.startsWith("[")) {
                        val arr = org.json.JSONArray(clean)
                        if (arr.length() >= 5) {
                            val pos = arr.optDouble(0, 0.0)
                            val dur = arr.optDouble(1, 0.0)
                            val paused = arr.optBoolean(2, true)
                            val ended = arr.optBoolean(3, false)
                            val rs = arr.optInt(4, 0)
                            AudioBridge.positionSec = pos
                            if (dur > 0) AudioBridge.durationSec = dur
                            AudioBridge.isPaused = paused
                            AudioBridge.isEnded = ended
                            AudioBridge.isBuffering = !ended && !ytPlayerPausedDesired && rs < 3 && pos <= 0.1
                        }
                    }
                }
            }
            AudioBridge.mainHandler.postDelayed(this, 350L)
        }
    }

    private fun stopYtWebViewPlayer() {
        ytPlayerGen += 1
        AudioBridge.externalWebViewMode = false
        AudioBridge.ytWebView = null
        ytPollScheduled = false
        AudioBridge.mainHandler.removeCallbacks(ytPollRunnable)
        AudioBridge.mainHandler.post {
            ytPlayerWebView?.let { wv ->
                runCatching {
                    wv.stopLoading()
                    wv.loadUrl("about:blank")
                    (wv.parent as? ViewGroup)?.removeView(wv)
                    wv.destroy()
                }
            }
            ytPlayerWebView = null
        }
    }

    private fun startYtWebViewPlayer(videoId: String) {
        val gen = ++ytPlayerGen
        ytPlayerPausedDesired = false
        AudioBridge.externalWebViewMode = true
        AudioBridge.lastError = null
        AudioBridge.isEnded = false
        AudioBridge.isBuffering = true
        AudioBridge.isPaused = false
        AudioBridge.positionSec = 0.0
        AudioBridge.durationSec = 0.0

        val ua = "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36"
        AudioBridge.mainHandler.post {
            if (ytPlayerGen != gen) return@post
            val existing = ytPlayerWebView
            val wv = if (existing != null) {
                existing.stopLoading()
                existing
            } else {
                WebView(activity).apply {
                    alpha = 0f
                    layoutParams = ViewGroup.LayoutParams(1, 1)
                    val cm = CookieManager.getInstance()
                    cm.setAcceptCookie(true)
                    cm.setAcceptThirdPartyCookies(this, true)
                    settings.apply {
                        javaScriptEnabled = true
                        domStorageEnabled = true
                        databaseEnabled = true
                        mediaPlaybackRequiresUserGesture = false
                        userAgentString = ua
                    }
                    val root = activity.window?.decorView as? ViewGroup
                    root?.addView(this)
                }
            }
            ytPlayerWebView = wv
            AudioBridge.ytWebView = wv
            AudioBridge.service?.ensureForeground()
            wv.onResume()
            wv.resumeTimers()
            wv.webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView?, url: String?) {
                    super.onPageFinished(view, url)
                    if (ytPlayerGen != gen) return
                    val js = "(function(){try{var p=function(){var v=document.querySelector('video,audio');if(v){v.muted=false;v.volume=${AudioBridge.currentVolume.coerceIn(0f, 1f)};if(v.paused)v.play().catch(function(){});}var b=document.querySelector('#play-pause-button,.ytmusic-player-bar tp-yt-paper-icon-button,button.ytp-large-play-button');if(b&&(!v||v.paused))b.click();};p();setTimeout(p,400);setTimeout(p,1100);}catch(e){}})();"
                    view?.evaluateJavascript(js, null)
                }
            }
            wv.loadUrl("https://music.youtube.com/watch?v=$videoId")
            if (!ytPollScheduled) {
                ytPollScheduled = true
                AudioBridge.mainHandler.postDelayed(ytPollRunnable, 350L)
            }
        }
    }

    private fun ensureServiceRunning(onReady: (AudioService) -> Unit) {
        val existing = AudioBridge.service
        if (existing != null) {
            AudioBridge.mainHandler.post { onReady(existing) }
            return
        }

        val intent = Intent(activity, AudioService::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            activity.startForegroundService(intent)
        } else {
            activity.startService(intent)
        }

        if (!controllerStarted) {
            controllerStarted = true
            val token = SessionToken(activity, ComponentName(activity, AudioService::class.java))
            val future = MediaController.Builder(activity, token).buildAsync()
            future.addListener({ /* keeps MediaSessionService bound */ }, MoreExecutors.directExecutor())
        }

        fun waitAndRun(tries: Int) {
            val svc = AudioBridge.service
            if (svc != null) {
                onReady(svc)
            } else if (tries > 0) {
                AudioBridge.mainHandler.postDelayed({ waitAndRun(tries - 1) }, 50L)
            }
        }
        AudioBridge.mainHandler.postDelayed({ waitAndRun(40) }, 50L)
    }

    @Command
    fun load(invoke: Invoke) {
        val args = invoke.parseArgs(LoadArgs::class.java)
        if (args.url.startsWith("webview-yt://")) {
            val vid = args.url.removePrefix("webview-yt://").trim()
            ensureServiceRunning { svc ->
                svc.stopPlayback()
                startYtWebViewPlayer(vid)
            }
        } else {
            stopYtWebViewPlayer()
            ensureServiceRunning { svc ->
                svc.loadTrack(args.url, args.proxy, args.userAgent)
            }
        }
        invoke.resolve()
    }

    @Command
    fun setPause(invoke: Invoke) {
        val args = invoke.parseArgs(PauseArgs::class.java)
        if (AudioBridge.externalWebViewMode) {
            ytPlayerPausedDesired = args.paused
            AudioBridge.isPaused = args.paused
            AudioBridge.mainHandler.post {
                val cmd = if (args.paused) "v.pause()" else "v.play().catch(function(){})"
                ytPlayerWebView?.evaluateJavascript("(function(){var v=document.querySelector('video,audio');if(v){$cmd;}})();", null)
            }
        } else {
            AudioBridge.service?.let { svc ->
                AudioBridge.mainHandler.post { svc.setPaused(args.paused) }
            }
        }
        invoke.resolve()
    }

    @Command
    fun seek(invoke: Invoke) {
        val args = invoke.parseArgs(SeekArgs::class.java)
        if (AudioBridge.externalWebViewMode) {
            AudioBridge.positionSec = args.position
            AudioBridge.mainHandler.post {
                ytPlayerWebView?.evaluateJavascript("(function(){var v=document.querySelector('video,audio');if(v)v.currentTime=${args.position};})();", null)
            }
        } else {
            AudioBridge.service?.let { svc ->
                AudioBridge.mainHandler.post { svc.seekTo(args.position) }
            }
        }
        invoke.resolve()
    }

    @Command
    fun setVolume(invoke: Invoke) {
        val args = invoke.parseArgs(VolumeArgs::class.java)
        AudioBridge.currentVolume = (args.volume / 100.0).toFloat().coerceIn(0f, 1f)
        if (AudioBridge.externalWebViewMode) {
            AudioBridge.mainHandler.post {
                ytPlayerWebView?.evaluateJavascript("(function(){var v=document.querySelector('video,audio');if(v)v.volume=${AudioBridge.currentVolume};})();", null)
            }
        } else {
            AudioBridge.service?.let { svc ->
                AudioBridge.mainHandler.post { svc.setVolumeLevel(args.volume) }
            }
        }
        invoke.resolve()
    }

    @Command
    fun setEq(invoke: Invoke) {
        val args = invoke.parseArgs(EqArgs::class.java)
        AudioBridge.service?.let { svc ->
            AudioBridge.mainHandler.post { svc.applyEq(args.bands, args.normalize) }
        }
        invoke.resolve()
    }

    @Command
    fun setMetadata(invoke: Invoke) {
        val args = invoke.parseArgs(MetadataArgs::class.java)
        AudioBridge.currentTitle = args.title
        AudioBridge.currentArtist = args.artist
        AudioBridge.currentCoverUrl = args.coverUrl
        AudioBridge.service?.let { svc ->
            AudioBridge.mainHandler.post { svc.updateMetadata(args.title, args.artist, args.coverUrl) }
        }
        invoke.resolve()
    }

    @Command
    fun stop(invoke: Invoke) {
        stopYtWebViewPlayer()
        AudioBridge.service?.let { svc ->
            AudioBridge.mainHandler.post { svc.stopPlayback() }
        }
        invoke.resolve()
    }

    @Command
    fun getState(invoke: Invoke) {
        val res = JSObject()
        res.put("position", AudioBridge.positionSec)
        res.put("duration", AudioBridge.durationSec)
        res.put("paused", AudioBridge.isPaused)
        res.put("buffering", AudioBridge.isBuffering)
        res.put("ended", AudioBridge.isEnded)
        val act = AudioBridge.consumeAction()
        if (act != null) {
            res.put("pendingAction", act)
        }
        val err = AudioBridge.consumeError()
        if (err != null) {
            res.put("error", err)
        }
        invoke.resolve(res)
    }

    @Command
    fun openUrl(invoke: Invoke) {
        val args = invoke.parseArgs(OpenUrlArgs::class.java)
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(args.url)).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        activity.startActivity(intent)
        invoke.resolve()
    }

    @Command
    fun startYtStreamResolve(invoke: Invoke) {
        val args = invoke.parseArgs(ResolveYtArgs::class.java)
        val videoId = args.videoId.trim()
        if (videoId.isEmpty()) {
            invoke.reject("empty videoId")
            return
        }
        val gen = YtResolveState.reset()
        val ua = "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36"

        activity.runOnUiThread {
            fun cleanupWebView(wv: WebView?) {
                if (wv == null) return
                try {
                    wv.stopLoading()
                    wv.loadUrl("about:blank")
                    (wv.parent as? ViewGroup)?.removeView(wv)
                    wv.destroy()
                } catch (_: Exception) {}
                if (YtResolveState.activeWebView === wv) {
                    YtResolveState.activeWebView = null
                }
            }

            cleanupWebView(YtResolveState.activeWebView)

            val wv = WebView(activity).apply {
                alpha = 0f
                layoutParams = ViewGroup.LayoutParams(1, 1)
            }
            YtResolveState.activeWebView = wv

            val cm = CookieManager.getInstance()
            cm.setAcceptCookie(true)
            cm.setAcceptThirdPartyCookies(wv, true)

            wv.settings.apply {
                javaScriptEnabled = true
                domStorageEnabled = true
                databaseEnabled = true
                mediaPlaybackRequiresUserGesture = false
                userAgentString = ua
            }

            wv.webViewClient = object : WebViewClient() {
                override fun shouldInterceptRequest(
                    view: WebView?,
                    request: WebResourceRequest?
                ): android.webkit.WebResourceResponse? {
                    val u = request?.url?.toString() ?: return null
                    if (
                        YtResolveState.generation == gen &&
                        YtResolveState.inProgress &&
                        u.contains("googlevideo.com/videoplayback") &&
                        (u.contains("mime=audio") || u.contains("itag=140") || u.contains("itag=251") || u.contains("itag=250") || u.contains("itag=249") || u.contains("itag=139"))
                    ) {
                        android.util.Log.i("ScoutDeckYT", "Intercepted [${request.method}] $u")
                        val isUmpOrPost = request.method.equals("POST", ignoreCase = true) || u.contains("ump=1")
                        if (isUmpOrPost) {
                            YtResolveState.streamUrl = "webview-yt://$videoId"
                            YtResolveState.userAgent = ua
                            YtResolveState.inProgress = false
                            AudioBridge.mainHandler.post { cleanupWebView(wv) }
                        } else {
                            val cleaned = u
                                .replace(Regex("([?&])range=[^&]*&?"), "$1")
                                .replace(Regex("([?&])rn=[^&]*&?"), "$1")
                                .replace(Regex("([?&])rbuf=[^&]*&?"), "$1")
                                .replace("?&", "?")
                                .trimEnd('&', '?')
                            YtResolveState.streamUrl = cleaned
                            YtResolveState.userAgent = ua
                            YtResolveState.inProgress = false
                            AudioBridge.mainHandler.post { cleanupWebView(wv) }
                        }
                    }
                    return null
                }

                override fun onPageFinished(view: WebView?, url: String?) {
                    super.onPageFinished(view, url)
                    if (YtResolveState.generation != gen || !YtResolveState.inProgress) return
                    val js = "(function(){try{var m=function(){document.querySelectorAll('video,audio').forEach(function(v){v.muted=true;v.volume=0;if(v.paused)v.play().catch(function(){});});};m();setTimeout(m,700);setTimeout(m,1600);var b=document.querySelector('#play-pause-button,.ytmusic-player-bar tp-yt-paper-icon-button,button.ytp-large-play-button');if(b)b.click();}catch(e){}})();"
                    view?.evaluateJavascript(js, null)
                }
            }

            val root = activity.window?.decorView as? ViewGroup
            root?.addView(wv)
            wv.loadUrl("https://music.youtube.com/watch?v=$videoId")

            AudioBridge.mainHandler.postDelayed({
                if (YtResolveState.generation == gen && YtResolveState.inProgress) {
                    YtResolveState.error = "WebView stream timeout"
                    YtResolveState.inProgress = false
                    cleanupWebView(wv)
                }
            }, 14000)
        }
        invoke.resolve()
    }

    @Command
    fun pollYtStreamResolve(invoke: Invoke) {
        val res = JSObject()
        res.put("inProgress", YtResolveState.inProgress)
        res.put("url", YtResolveState.streamUrl ?: "")
        res.put("userAgent", YtResolveState.userAgent ?: "")
        res.put("error", YtResolveState.error ?: "")
        invoke.resolve(res)
    }

    @Command
    fun startAuthWebView(invoke: Invoke) {
        val args = invoke.parseArgs(AuthWebArgs::class.java)
        val mode = args.mode
        val proxyPort = args.proxyPort
        AuthState.reset(mode)

        activity.runOnUiThread {
            try {
                AuthState.activeDialog?.dismiss()
            } catch (_: Exception) {}

            val dialog = Dialog(activity, android.R.style.Theme_Black_NoTitleBar_Fullscreen)
            AuthState.activeDialog = dialog

            val root = LinearLayout(activity).apply {
                orientation = LinearLayout.VERTICAL
                setBackgroundColor(Color.parseColor("#0B0D13"))
                layoutParams = ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT
                )
            }

            val header = LinearLayout(activity).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setBackgroundColor(Color.parseColor("#121520"))
                setPadding(36, 48, 24, 24)
            }

            val titleView = TextView(activity).apply {
                text = if (mode == "vk") "Вход в VK Музыку" else "Вход в YouTube Music"
                setTextColor(Color.WHITE)
                textSize = 16f
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
            }

            val closeBtn = Button(activity).apply {
                text = "Закрыть"
                setTextColor(Color.WHITE)
                setBackgroundColor(Color.parseColor("#2A2F42"))
                setOnClickListener {
                    if (AuthState.inProgress) {
                        AuthState.error = "Вход отменён пользователем"
                        AuthState.inProgress = false
                    }
                    dialog.dismiss()
                }
            }

            header.addView(titleView)
            header.addView(closeBtn)

            val statusView = TextView(activity).apply {
                setBackgroundColor(Color.parseColor("#1B1F2E"))
                setTextColor(Color.parseColor("#FBBF24"))
                textSize = 12f
                setPadding(36, 16, 36, 16)
                visibility = View.GONE
            }

            val webView = WebView(activity).apply {
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    0,
                    1f
                )
            }

            val cm = CookieManager.getInstance()
            cm.setAcceptCookie(true)
            cm.setAcceptThirdPartyCookies(webView, true)

            webView.settings.apply {
                javaScriptEnabled = true
                domStorageEnabled = true
                databaseEnabled = true
                useWideViewPort = true
                loadWithOverviewMode = true
                // Omit "; wv" so Google Sign-In does not reject with disallowed_useragent
                userAgentString = "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36"
            }

            val uiExecutor = Executor { cmd -> AudioBridge.mainHandler.post(cmd) }
            var proxyApplied = false
            var closed = false
            val pollHandler = Handler(Looper.getMainLooper())
            var vkSidSeenTicks = 0
            var currentPageUrl: String? = null

            fun tryExtractVkCookie(): Boolean {
                if (closed || !AuthState.inProgress) return false
                cm.flush()
                val vkUrls = arrayOf(
                    "https://vk.ru",
                    "https://m.vk.ru",
                    "https://login.vk.ru",
                    "https://id.vk.ru",
                    "https://vk.com",
                    "https://login.vk.com"
                )
                val map = LinkedHashMap<String, String>()
                for (u in vkUrls) {
                    val raw = cm.getCookie(u) ?: continue
                    for (part in raw.split(';')) {
                        val kv = part.trim().split('=', limit = 2)
                        if (kv.size == 2) {
                            val k = kv[0].trim()
                            val v = kv[1].trim()
                            if (k.isNotEmpty() && v.isNotEmpty()) {
                                map[k] = v
                            }
                        }
                    }
                }
                if (map.containsKey("remixsid") || map.containsKey("remixnsid")) {
                    vkSidSeenTicks += 1
                    val cur = currentPageUrl ?: ""
                    val stillOnAuthRedirect = cur.startsWith("https://id.vk.ru") || cur.startsWith("https://login.vk.ru")
                    if (stillOnAuthRedirect && vkSidSeenTicks < 3) {
                        return false
                    }
                    val cookieStr = map.entries.joinToString("; ") { "${it.key}=${it.value}" }
                    AuthState.cookie = cookieStr
                    AuthState.authType = "vk"
                    AuthState.inProgress = false
                    closed = true
                    dialog.dismiss()
                    return true
                }
                return false
            }

            fun tryExtractYtCookie(url: String?): Boolean {
                if (closed || !AuthState.inProgress) return false
                val targetUrl = url ?: currentPageUrl ?: ""
                if (!targetUrl.startsWith("https://music.youtube.com") && cm.getCookie("https://music.youtube.com") == null) {
                    return false
                }
                cm.flush()
                val raw = cm.getCookie("https://music.youtube.com") ?: return false
                val map = LinkedHashMap<String, String>()
                var sapisid: String? = null
                for (part in raw.split(';')) {
                    val kv = part.trim().split('=', limit = 2)
                    if (kv.size == 2) {
                        val k = kv[0].trim()
                        val v = kv[1].trim()
                        if (k.isNotEmpty() && v.isNotEmpty()) {
                            map[k] = v
                            if (k == "SAPISID" || k == "__Secure-3PAPISID" || k == "__Secure-1PAPISID") {
                                if (sapisid == null || k == "SAPISID") {
                                    sapisid = v
                                }
                            }
                        }
                    }
                }
                if (sapisid != null && targetUrl.startsWith("https://music.youtube.com")) {
                    val cookieStr = map.entries.joinToString("; ") { "${it.key}=${it.value}" }
                    AuthState.cookie = cookieStr
                    AuthState.sapisid = sapisid
                    AuthState.authType = "yt"
                    AuthState.inProgress = false
                    closed = true
                    dialog.dismiss()
                    return true
                }
                return false
            }

            val pollRunnable = object : Runnable {
                override fun run() {
                    if (closed || !AuthState.inProgress) return
                    val done = if (mode == "vk") {
                        tryExtractVkCookie()
                    } else {
                        tryExtractYtCookie(currentPageUrl)
                    }
                    if (!done && !closed && AuthState.inProgress) {
                        pollHandler.postDelayed(this, 800)
                    }
                }
            }

            webView.webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
                    val u = request?.url?.toString() ?: return false
                    if (!u.startsWith("http://") && !u.startsWith("https://")) {
                        // Prevent ERR_UNKNOWN_URL_SCHEME on vk:// or intent:// links
                        return true
                    }
                    currentPageUrl = u
                    return false
                }

                override fun onPageStarted(view: WebView?, url: String?, favicon: android.graphics.Bitmap?) {
                    super.onPageStarted(view, url, favicon)
                    currentPageUrl = url
                    statusView.visibility = View.GONE
                }

                override fun onPageFinished(view: WebView?, url: String?) {
                    super.onPageFinished(view, url)
                    currentPageUrl = url
                    if (mode == "vk") {
                        tryExtractVkCookie()
                    } else if (mode == "yt") {
                        tryExtractYtCookie(url)
                    }
                }

                override fun onReceivedError(view: WebView?, request: WebResourceRequest?, error: WebResourceError?) {
                    super.onReceivedError(view, request, error)
                    if (request?.isForMainFrame == true) {
                        val desc = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) error?.description?.toString() ?: "" else ""
                        val code = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) error?.errorCode ?: 0 else 0
                        statusView.text = "Сеть: $desc ($code). Если вход не открывается — включите VPN или вставьте cookie вручную."
                        statusView.visibility = View.VISIBLE
                    }
                }
            }

            dialog.setOnCancelListener {
                closed = true
                pollHandler.removeCallbacks(pollRunnable)
                if (AuthState.inProgress) {
                    AuthState.error = "Вход отменён"
                    AuthState.inProgress = false
                }
            }

            dialog.setOnDismissListener {
                closed = true
                pollHandler.removeCallbacks(pollRunnable)
                if (proxyApplied && WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE)) {
                    try {
                        ProxyController.getInstance().clearProxyOverride(uiExecutor) {}
                    } catch (_: Exception) {}
                }
                webView.destroy()
                if (AuthState.activeDialog === dialog) {
                    AuthState.activeDialog = null
                }
            }

            root.addView(header)
            root.addView(statusView)
            root.addView(webView)
            dialog.setContentView(root)
            dialog.show()

            val startUrl = if (mode == "vk") {
                "https://vk.ru/"
            } else {
                "https://accounts.google.com/ServiceLogin?continue=https://music.youtube.com/"
            }

            if (mode == "yt" && proxyPort > 0 && WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE)) {
                try {
                    val proxyConfig = ProxyConfig.Builder()
                        .addProxyRule("127.0.0.1:$proxyPort")
                        .addBypassRule("localhost")
                        .addBypassRule("127.0.0.1")
                        .addBypassRule("*.localhost")
                        .addBypassRule("<-loopback>")
                        .build()
                    proxyApplied = true
                    ProxyController.getInstance().setProxyOverride(proxyConfig, uiExecutor) {
                        if (!closed) {
                            webView.loadUrl(startUrl)
                        }
                    }
                } catch (_: Exception) {
                    proxyApplied = false
                    webView.loadUrl(startUrl)
                }
            } else {
                webView.loadUrl(startUrl)
            }

            pollHandler.postDelayed(pollRunnable, 1000)
        }

        invoke.resolve()
    }

    @Command
    fun pollAuthResult(invoke: Invoke) {
        val res = JSObject()
        res.put("inProgress", AuthState.inProgress)
        if (!AuthState.inProgress) {
            AuthState.authType?.let { res.put("type", it) }
            AuthState.token?.let { res.put("token", it) }
            AuthState.cookie?.let { res.put("cookie", it) }
            AuthState.sapisid?.let { res.put("sapisid", it) }
            AuthState.error?.let { res.put("error", it) }
            AuthState.token = null
            AuthState.cookie = null
            AuthState.sapisid = null
            AuthState.error = null
        }
        invoke.resolve(res)
    }
}
