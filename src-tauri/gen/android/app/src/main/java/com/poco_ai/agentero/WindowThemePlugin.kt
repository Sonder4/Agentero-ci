package com.poco_ai.agentero

import android.app.Activity
import android.graphics.RectF
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@TauriPlugin
class WindowThemePlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun setTheme(invoke: Invoke) {
    val preference = invoke.getArgs().getString("preference")
    activity.runOnUiThread {
      (activity as MainActivity).setWindowTheme(preference)
      invoke.resolve()
    }
  }

  @Command
  fun setTabletFullscreen(invoke: Invoke) {
    val fullscreen = invoke.getArgs().getBoolean("fullscreen")
    activity.runOnUiThread {
      (activity as MainActivity).tabletWindow.setFullscreen(fullscreen)
      invoke.resolve()
    }
  }

  @Command
  fun setGestureRegions(invoke: Invoke) {
    val args = invoke.getArgs()
    val viewportWidth = args.getDouble("viewportWidth").toFloat()
    val array = args.getJSONArray("regions")
    val regions = (0 until minOf(2, array.length())).map { index ->
      val rect = array.getJSONArray(index)
      RectF(rect.getDouble(0).toFloat(), rect.getDouble(1).toFloat(),
        rect.getDouble(2).toFloat(), rect.getDouble(3).toFloat())
    }
    activity.runOnUiThread {
      (activity as MainActivity).tabletWindow.setGestureRegions(regions, viewportWidth)
      invoke.resolve()
    }
  }
}
