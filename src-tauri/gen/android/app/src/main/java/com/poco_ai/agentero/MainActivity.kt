package com.poco_ai.agentero

import android.content.res.Configuration
import android.graphics.Color
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.WindowInsetsControllerCompat

class MainActivity : TauriActivity() {
  private var bridgeMulticastLock: WifiManager.MulticastLock? = null
  private var themePreference: String? = null
  internal val tabletWindow = TabletWindowController(this)
  // Let the workspace handle Back on tablets before Android's default action.
  override val handleBackNavigation: Boolean
    get() = resources.configuration.smallestScreenWidthDp < 600

  override fun onCreate(savedInstanceState: Bundle?) {
    // The content frame provides the background behind the transparent bars.
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT),
    )
    super.onCreate(savedInstanceState)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && resources.configuration.smallestScreenWidthDp >= 600) {
      window.attributes = window.attributes.apply {
        layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
      }
    }
    tabletWindow.attach(findViewById(android.R.id.content))
    applyWindowTheme()
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    webView.setBackgroundColor(surfaceColor())
    tabletWindow.webView = webView
  }

  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    applyWindowTheme()
    tabletWindow.restore()
  }

  override fun onResume() {
    super.onResume()
    tabletWindow.restore()
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) tabletWindow.restore()
  }

  override fun dispatchTouchEvent(event: MotionEvent): Boolean {
    tabletWindow.trackTouch(event)
    return super.dispatchTouchEvent(event)
  }

  override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
    tabletWindow.trackHover(event)
    return super.dispatchGenericMotionEvent(event)
  }

  internal fun setWindowTheme(preference: String) {
    themePreference = preference
    applyWindowTheme()
  }

  private fun applyWindowTheme() {
    val dark = isDarkTheme()
    val surface = surfaceColor(dark)
    window.decorView.setBackgroundColor(surface)
    findViewById<View>(android.R.id.content)?.setBackgroundColor(surface)
    WindowInsetsControllerCompat(window, window.decorView).apply {
      isAppearanceLightStatusBars = !dark
      isAppearanceLightNavigationBars = !dark
    }
  }

  override fun onStart() {
    super.onStart()
    val wifi = applicationContext.getSystemService(WifiManager::class.java) ?: return
    try {
      bridgeMulticastLock = wifi.createMulticastLock("agentero-bridge-mdns").apply {
        setReferenceCounted(false)
        acquire()
      }
    } catch (error: SecurityException) {
      Log.w("AgenteroBridge", "Could not enable Wi-Fi multicast for LAN discovery", error)
    }
  }

  override fun onStop() {
    tabletWindow.clearPen()
    bridgeMulticastLock?.let { if (it.isHeld) it.release() }
    bridgeMulticastLock = null
    super.onStop()
  }

  /**
   * sRGB of the web theme's `--background`: light oklch(0.995 0.002 260),
   * dark oklch(0.155 0.006 260). Painted behind the bars so the status and
   * gesture areas blend into the page.
   */
  private fun surfaceColor(dark: Boolean = isDarkTheme()): Int =
    if (dark) Color.rgb(12, 13, 15) else Color.rgb(253, 253, 254)

  private fun isDarkTheme(): Boolean {
    val config = resources.configuration
    return when (themePreference) {
      "dark" -> true
      "light" -> false
      // Match the tablet's default during cold start, before React hydrates.
      null -> config.smallestScreenWidthDp >= 600 || systemIsDark(config)
      else -> systemIsDark(config)
    }
  }

  private fun systemIsDark(config: Configuration): Boolean =
    (config.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
      Configuration.UI_MODE_NIGHT_YES
}
