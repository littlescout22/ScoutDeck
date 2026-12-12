package ru.littlescout.unimusic

import android.app.Activity
import android.content.ComponentName
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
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

@TauriPlugin
class AudioPlugin(private val activity: Activity) : Plugin(activity) {
    private var controllerStarted = false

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
        ensureServiceRunning { svc ->
            svc.loadTrack(args.url, args.proxy, args.userAgent)
        }
        invoke.resolve()
    }

    @Command
    fun setPause(invoke: Invoke) {
        val args = invoke.parseArgs(PauseArgs::class.java)
        AudioBridge.service?.let { svc ->
            AudioBridge.mainHandler.post { svc.setPaused(args.paused) }
        }
        invoke.resolve()
    }

    @Command
    fun seek(invoke: Invoke) {
        val args = invoke.parseArgs(SeekArgs::class.java)
        AudioBridge.service?.let { svc ->
            AudioBridge.mainHandler.post { svc.seekTo(args.position) }
        }
        invoke.resolve()
    }

    @Command
    fun setVolume(invoke: Invoke) {
        val args = invoke.parseArgs(VolumeArgs::class.java)
        AudioBridge.service?.let { svc ->
            AudioBridge.mainHandler.post { svc.setVolumeLevel(args.volume) }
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
}
