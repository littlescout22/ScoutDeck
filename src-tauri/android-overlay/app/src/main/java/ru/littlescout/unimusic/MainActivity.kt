package ru.littlescout.unimusic

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.webkit.WebView
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

class MainActivity : TauriActivity() {
  private var mainWebView: WebView? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      if (ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
        ActivityCompat.requestPermissions(this, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1001)
      }
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    mainWebView = webView
  }

  private fun keepBackgroundPlaybackTimersAlive() {
    if (!AudioBridge.isPaused || AudioBridge.externalWebViewMode) {
      mainWebView?.resumeTimers()
      AudioBridge.service?.keepWebViewAlive()
      AudioBridge.mainHandler.postDelayed({
        mainWebView?.resumeTimers()
        AudioBridge.service?.keepWebViewAlive()
      }, 80L)
    }
  }

  override fun onPause() {
    super.onPause()
    keepBackgroundPlaybackTimersAlive()
  }

  override fun onStop() {
    super.onStop()
    keepBackgroundPlaybackTimersAlive()
  }
}
