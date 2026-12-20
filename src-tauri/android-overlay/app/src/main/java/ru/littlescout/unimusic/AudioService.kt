package ru.littlescout.unimusic

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.audiofx.Equalizer
import android.media.audiofx.LoudnessEnhancer
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.webkit.WebView
import androidx.annotation.OptIn
import androidx.core.app.NotificationCompat
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import okhttp3.OkHttpClient
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.URI
import java.util.concurrent.TimeUnit
import kotlin.math.roundToInt

object AudioBridge {
    val mainHandler = Handler(Looper.getMainLooper())

    @Volatile var service: AudioService? = null
    @Volatile var ytWebView: WebView? = null
    @Volatile var positionSec: Double = 0.0
    @Volatile var durationSec: Double = 0.0
    @Volatile var isPaused: Boolean = true
    @Volatile var isBuffering: Boolean = false
    @Volatile var isEnded: Boolean = false
    @Volatile var pendingAction: String? = null
    @Volatile var lastError: String? = null
    @Volatile var externalWebViewMode: Boolean = false

    @Volatile var currentTitle: String = "ScoutDeck"
    @Volatile var currentArtist: String = ""
    @Volatile var currentCoverUrl: String? = null
    @Volatile var currentVolume: Float = 0.85f

    fun consumeAction(): String? {
        val act = pendingAction
        pendingAction = null
        return act
    }

    fun consumeError(): String? {
        val err = lastError
        lastError = null
        return err
    }
}

class AudioService : MediaSessionService() {
    companion object {
        private const val CHANNEL_ID = "scoutdeck_playback"
        private const val NOTIFICATION_ID = 1001
    }

    private var player: ExoPlayer? = null
    private var mediaSession: MediaSession? = null
    private var equalizer: Equalizer? = null
    private var loudness: LoudnessEnhancer? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var isForegroundStarted = false
    private val pollHandler = Handler(Looper.getMainLooper())

    private val pollRunnable = object : Runnable {
        override fun run() {
            if (AudioBridge.externalWebViewMode) {
                keepWebViewAlive()
            } else {
                player?.let { p ->
                    AudioBridge.positionSec = (p.currentPosition.coerceAtLeast(0L)) / 1000.0
                    val dur = p.duration
                    if (dur != C.TIME_UNSET && dur > 0) {
                        AudioBridge.durationSec = dur / 1000.0
                    }
                    AudioBridge.isPaused = !p.playWhenReady || p.playbackState == Player.STATE_ENDED || p.playbackState == Player.STATE_IDLE
                    AudioBridge.isBuffering = p.playbackState == Player.STATE_BUFFERING
                    AudioBridge.isEnded = p.playbackState == Player.STATE_ENDED
                }
            }
            pollHandler.postDelayed(this, 300L)
        }
    }

    private fun acquireWakeLock() {
        runCatching {
            if (wakeLock?.isHeld == false) {
                wakeLock?.acquire(4 * 60 * 60 * 1000L)
            }
        }
    }

    private fun releaseWakeLock() {
        runCatching {
            if (wakeLock?.isHeld == true) {
                wakeLock?.release()
            }
        }
    }

    fun keepWebViewAlive() {
        AudioBridge.mainHandler.post {
            AudioBridge.ytWebView?.let { wv ->
                runCatching {
                    wv.onResume()
                    wv.resumeTimers()
                }
            }
        }
    }

    private fun buildNotification(): Notification {
        val launchIntent = packageManager.getLaunchIntentForPackage(packageName)
        val pendingIntent = if (launchIntent != null) {
            PendingIntent.getActivity(
                this,
                0,
                launchIntent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
        } else null
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentTitle(AudioBridge.currentTitle.ifBlank { "ScoutDeck" })
            .setContentText(AudioBridge.currentArtist)
            .setContentIntent(pendingIntent)
            .setOngoing(!AudioBridge.isPaused)
            .setOnlyAlertOnce(true)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setCategory(NotificationCompat.CATEGORY_TRANSPORT)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .build()
    }

    fun ensureForeground() {
        runCatching {
            val n = buildNotification()
            if (!isForegroundStarted) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    startForeground(NOTIFICATION_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
                } else {
                    startForeground(NOTIFICATION_ID, n)
                }
                isForegroundStarted = true
            } else {
                val mgr = getSystemService(NotificationManager::class.java)
                mgr?.notify(NOTIFICATION_ID, n)
            }
        }
    }

    @OptIn(UnstableApi::class)
    override fun onCreate() {
        super.onCreate()
        AudioBridge.service = this
        ensureNotificationChannel()
        val pm = getSystemService(Context.POWER_SERVICE) as? PowerManager
        wakeLock = pm?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "ScoutDeck::PlaybackWakeLock")?.apply {
            setReferenceCounted(false)
        }
        ensureForeground()

        val audioAttrs = AudioAttributes.Builder()
            .setUsage(C.USAGE_MEDIA)
            .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
            .build()

        val exo = ExoPlayer.Builder(this)
            .setAudioAttributes(audioAttrs, true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .build()
        exo.volume = AudioBridge.currentVolume

        exo.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(playbackState: Int) {
                AudioBridge.isBuffering = playbackState == Player.STATE_BUFFERING
                AudioBridge.isEnded = playbackState == Player.STATE_ENDED
                if (playbackState == Player.STATE_READY) {
                    val d = exo.duration
                    if (d != C.TIME_UNSET && d > 0) {
                        AudioBridge.durationSec = d / 1000.0
                    }
                    initAudioEffects(exo.audioSessionId)
                }
                if (playbackState == Player.STATE_ENDED || playbackState == Player.STATE_IDLE) {
                    if (!AudioBridge.externalWebViewMode) releaseWakeLock()
                }
            }

            override fun onIsPlayingChanged(isPlaying: Boolean) {
                AudioBridge.isPaused = !isPlaying && !exo.playWhenReady
                if (isPlaying || exo.playWhenReady) {
                    acquireWakeLock()
                    ensureForeground()
                } else if (!AudioBridge.externalWebViewMode) {
                    releaseWakeLock()
                }
            }

            override fun onPlayerError(error: PlaybackException) {
                exo.playWhenReady = false
                val msg = error.message ?: "Stream playback error"
                AudioBridge.lastError = "${error.errorCodeName}: $msg"
                AudioBridge.isBuffering = false
                AudioBridge.isPaused = true
                if (!AudioBridge.externalWebViewMode) releaseWakeLock()
            }
        })

        val forwardingPlayer = object : ForwardingPlayer(exo) {
            override fun getAvailableCommands(): Player.Commands {
                return super.getAvailableCommands().buildUpon()
                    .add(Player.COMMAND_SEEK_TO_NEXT)
                    .add(Player.COMMAND_SEEK_TO_PREVIOUS)
                    .build()
            }

            override fun seekToNext() {
                AudioBridge.pendingAction = "next"
            }

            override fun seekToNextMediaItem() {
                AudioBridge.pendingAction = "next"
            }

            override fun seekToPrevious() {
                AudioBridge.pendingAction = "prev"
            }

            override fun seekToPreviousMediaItem() {
                AudioBridge.pendingAction = "prev"
            }
        }

        val launchIntent = packageManager.getLaunchIntentForPackage(packageName)
        val pendingIntent = if (launchIntent != null) {
            PendingIntent.getActivity(
                this,
                0,
                launchIntent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
        } else null

        val sessionBuilder = MediaSession.Builder(this, forwardingPlayer)
        if (pendingIntent != null) {
            sessionBuilder.setSessionActivity(pendingIntent)
        }
        mediaSession = sessionBuilder.build()
        player = exo
        pollHandler.post(pollRunnable)
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? {
        return mediaSession
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        ensureForeground()
        return super.onStartCommand(intent, flags, startId)
    }

    override fun onDestroy() {
        pollHandler.removeCallbacks(pollRunnable)
        releaseWakeLock()
        equalizer?.release()
        loudness?.release()
        mediaSession?.release()
        player?.release()
        AudioBridge.service = null
        super.onDestroy()
    }

    private fun ensureNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val mgr = getSystemService(NotificationManager::class.java)
            val ch = NotificationChannel(
                "scoutdeck_playback",
                "ScoutDeck Playback",
                NotificationManager.IMPORTANCE_LOW
            )
            mgr?.createNotificationChannel(ch)
        }
    }

    private fun initAudioEffects(sessionId: Int) {
        if (sessionId == C.AUDIO_SESSION_ID_UNSET || sessionId == 0) return
        if (equalizer == null) {
            runCatching {
                equalizer = Equalizer(0, sessionId).apply { enabled = true }
            }
        }
        if (loudness == null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.KITKAT) {
            runCatching {
                loudness = LoudnessEnhancer(sessionId).apply { enabled = false }
            }
        }
    }

    @OptIn(UnstableApi::class)
    fun loadTrack(url: String, proxyUrl: String?, userAgent: String?) {
        val exo = player ?: return
        AudioBridge.externalWebViewMode = false
        AudioBridge.lastError = null
        AudioBridge.isEnded = false
        AudioBridge.positionSec = 0.0
        AudioBridge.durationSec = 0.0

        val okBuilder = OkHttpClient.Builder()
            .connectTimeout(15, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)

        if (!proxyUrl.isNullOrBlank()) {
            runCatching {
                val uri = URI(proxyUrl.trim())
                val host = uri.host ?: "127.0.0.1"
                val port = if (uri.port > 0) uri.port else 1080
                val pType = if (uri.scheme?.startsWith("socks", ignoreCase = true) == true) {
                    Proxy.Type.SOCKS
                } else {
                    Proxy.Type.HTTP
                }
                okBuilder.proxy(Proxy(pType, InetSocketAddress(host, port)))
            }
        }

        val ua = userAgent ?: "Mozilla/5.0 (Linux; Android 13) ScoutDeck/2.0"
        val httpFactory = OkHttpDataSource.Factory(okBuilder.build())
            .setUserAgent(ua)
        if (url.contains("googlevideo.com") && ua.startsWith("Mozilla/")) {
            httpFactory.setDefaultRequestProperties(
                mapOf(
                    "Origin" to "https://music.youtube.com",
                    "Referer" to "https://music.youtube.com/"
                )
            )
        }
        val dataSourceFactory = DefaultDataSource.Factory(this, httpFactory)
        val mediaSourceFactory = DefaultMediaSourceFactory(dataSourceFactory)

        val metadata = MediaMetadata.Builder()
            .setTitle(AudioBridge.currentTitle)
            .setArtist(AudioBridge.currentArtist)
            .apply {
                AudioBridge.currentCoverUrl?.let { setArtworkUri(Uri.parse(it)) }
            }
            .build()

        val item = MediaItem.Builder()
            .setUri(url)
            .setMediaMetadata(metadata)
            .build()

        exo.setMediaSource(mediaSourceFactory.createMediaSource(item))
        exo.prepare()
        exo.playWhenReady = true
        acquireWakeLock()
        ensureForeground()
    }

    fun setPaused(paused: Boolean) {
        player?.playWhenReady = !paused
        if (!paused) {
            acquireWakeLock()
            ensureForeground()
        } else if (!AudioBridge.externalWebViewMode) {
            releaseWakeLock()
        }
    }

    fun seekTo(posSec: Double) {
        player?.seekTo((posSec * 1000.0).toLong().coerceAtLeast(0L))
    }

    fun setVolumeLevel(volPercent: Double) {
        val v = (volPercent / 100.0).toFloat().coerceIn(0f, 1f)
        AudioBridge.currentVolume = v
        player?.volume = v
    }

    fun updateMetadata(title: String, artist: String, coverUrl: String?) {
        AudioBridge.currentTitle = title
        AudioBridge.currentArtist = artist
        AudioBridge.currentCoverUrl = coverUrl
        ensureForeground()
        val exo = player ?: return
        val idx = exo.currentMediaItemIndex
        val current = exo.currentMediaItem ?: return
        if (idx == C.INDEX_UNSET || idx < 0 || idx >= exo.mediaItemCount) return
        val meta = MediaMetadata.Builder()
            .setTitle(title)
            .setArtist(artist)
            .apply {
                coverUrl?.let { setArtworkUri(Uri.parse(it)) }
            }
            .build()
        val updated = current.buildUpon().setMediaMetadata(meta).build()
        exo.replaceMediaItem(idx, updated)
    }

    fun applyEq(bands: List<Double>, normalize: Boolean) {
        val eq = equalizer
        if (eq != null && bands.isNotEmpty()) {
            runCatching {
                val freqs10 = intArrayOf(32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000)
                val numBands = eq.numberOfBands.toInt()
                val range = eq.bandLevelRange
                val minLvl = range[0].toInt()
                val maxLvl = range[1].toInt()
                for (b in 0 until numBands) {
                    val centerHz = eq.getCenterFreq(b.toShort()) / 1000
                    var bestIdx = 0
                    var bestDiff = Int.MAX_VALUE
                    for (i in freqs10.indices) {
                        val diff = kotlin.math.abs(freqs10[i] - centerHz)
                        if (diff < bestDiff) {
                            bestDiff = diff
                            bestIdx = i
                        }
                    }
                    val db = bands.getOrElse(bestIdx) { 0.0 }.coerceIn(-12.0, 12.0)
                    val mb = (db * 100.0).roundToInt().coerceIn(minLvl, maxLvl).toShort()
                    eq.setBandLevel(b.toShort(), mb)
                }
            }
        }
        loudness?.let { le ->
            runCatching {
                le.enabled = normalize
                if (normalize) {
                    le.setTargetGain(350)
                }
            }
        }
    }

    fun stopPlayback() {
        player?.stop()
        AudioBridge.isPaused = true
        if (!AudioBridge.externalWebViewMode) releaseWakeLock()
    }
}
