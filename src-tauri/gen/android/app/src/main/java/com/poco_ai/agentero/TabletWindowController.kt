package com.poco_ai.agentero

import android.graphics.Rect
import android.graphics.RectF
import android.os.Build
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.webkit.WebView
import androidx.activity.BackEventCompat
import androidx.activity.OnBackPressedCallback
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlin.math.roundToInt

internal class TabletWindowController(private val activity: MainActivity) {
  var webView: WebView? = null
  private var content: View? = null
  private var lastInsets: WindowInsetsCompat? = null
  private var tablet = false
  private var fullscreen = false
  private var backPending = false
  private var penDown = false
  private var penBack = false
  private var penCancelledAt = Long.MIN_VALUE
  private var penPoint: Pair<Float, Float>? = null
  private var handleRegions = emptyList<RectF>()
  private var viewportWidth = 0f
  private var publishedInsets: Insets? = null
  private var publishedBottomGesture: Int? = null

  private val backCallback = object : OnBackPressedCallback(false) {
    override fun handleOnBackStarted(backEvent: BackEventCompat) {
      penBack = penDown || penJustCancelled()
    }

    override fun handleOnBackCancelled() {
      penBack = false
    }

    override fun handleOnBackPressed() {
      val fromPen = penBack || penDown || penJustCancelled()
      penBack = false
      if (fromPen || backPending) return
      val view = webView ?: return
      backPending = true
      // A cancelled DOM event means exactly one workspace layer handled Back.
      view.evaluateJavascript(
        "window.dispatchEvent(new Event('agentero:android-back', { cancelable: true }))",
      ) { unhandled ->
        backPending = false
        if (unhandled == "true" && !activity.isFinishing && !activity.isDestroyed && activity.hasWindowFocus()) {
          isEnabled = false
          try {
            activity.onBackPressedDispatcher.onBackPressed()
          } finally {
            isEnabled = tablet
          }
        }
      }
    }
  }

  fun attach(view: View) {
    content = view
    activity.onBackPressedDispatcher.addCallback(activity, backCallback)
    ViewCompat.setOnApplyWindowInsetsListener(view) { _, insets ->
      lastInsets = insets
      applyInsets(insets)
      WindowInsetsCompat.CONSUMED
    }
    view.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> updateExclusions() }
    ViewCompat.requestApplyInsets(view)
  }

  fun setFullscreen(enabled: Boolean) {
    tablet = true
    fullscreen = enabled
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      activity.window.isNavigationBarContrastEnforced = false
    }
    backCallback.isEnabled = true
    publishedInsets = null
    restore()
  }

  fun restore() {
    if (!tablet) return
    val controller = WindowInsetsControllerCompat(activity.window, activity.window.decorView)
    controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
    if (fullscreen) controller.hide(WindowInsetsCompat.Type.systemBars())
    else controller.show(WindowInsetsCompat.Type.systemBars())
    lastInsets?.let(::applyInsets)
    content?.let { ViewCompat.requestApplyInsets(it) }
  }

  private fun applyInsets(insets: WindowInsetsCompat) {
    val view = content ?: return
    val barsAndCutout = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
    val imeType = WindowInsetsCompat.Type.ime()
    if (!tablet) {
      val bars = insets.getInsets(barsAndCutout)
      view.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, insets.getInsets(imeType).bottom))
      return
    }
    val ime = if (insets.isVisible(imeType)) insets.getInsets(imeType).bottom else 0
    // Keep the visible surface edge-to-edge. The native frame only consumes
    // keyboard height, and the web workspace positions its controls inside
    // these safe insets. Ignore transient bar visibility during fullscreen.
    val safe = insets.getInsetsIgnoringVisibility(
      if (fullscreen) WindowInsetsCompat.Type.displayCutout() else barsAndCutout,
    )
    val gestureBottom = insets.getInsetsIgnoringVisibility(
      WindowInsetsCompat.Type.mandatorySystemGestures(),
    ).bottom
    view.setPadding(0, 0, 0, ime)
    val bottom = maxOf(0, safe.bottom - ime)
    // Immersive fullscreen draws to the bottom edge. mandatorySystemGestures
    // stays as tall as the hidden navigation bar (69 px landscape / 59 px
    // portrait on the Pad 7 Pro), and reserving it left an empty strip under
    // the workspace. Taps in that strip still reach the WebView; only the
    // swipe that reveals the transient bars is reserved, and those bars
    // overlay the content without a relayout. Windowed mode keeps the gap.
    val gestureGap = if (fullscreen) 0 else maxOf(0, gestureBottom - maxOf(safe.bottom, ime))
    publishInsets(Insets.of(safe.left, safe.top, safe.right, bottom), gestureGap)
    updateExclusions()
  }

  private fun publishInsets(safe: Insets, bottomGesture: Int) {
    val browser = webView ?: return
    if (publishedInsets == safe && publishedBottomGesture == bottomGesture) return
    publishedInsets = safe
    publishedBottomGesture = bottomGesture
    val values = listOf(safe.top, safe.right, safe.bottom, safe.left).joinToString(",")
    // The renderer may set its own font scale. devicePixelRatio converts the
    // native physical pixels to CSS pixels independently of that setting.
    browser.evaluateJavascript("""
      (() => {
        const root = document.documentElement;
        if (!root) return;
        root.dataset.androidTablet = '';
        const ratio = window.devicePixelRatio || 1;
        [$values].forEach((value, index) => {
          const side = ['top', 'right', 'bottom', 'left'][index];
          root.style.setProperty('--tablet-safe-' + side, (value / ratio) + 'px');
        });
        root.style.setProperty('--tablet-gesture-bottom', ($bottomGesture / ratio) + 'px');
      })()
    """.trimIndent(), null)
  }

  fun setGestureRegions(regions: List<RectF>, width: Float) {
    if (!width.isFinite() || width <= 0f) return
    viewportWidth = width
    handleRegions = regions
    updateExclusions()
  }

  fun trackTouch(event: MotionEvent) {
    if (!tablet) return
    val isPen = event.isPen()
    when (event.actionMasked) {
      MotionEvent.ACTION_DOWN -> {
        penBack = false
        penCancelledAt = Long.MIN_VALUE
        penDown = isPen
        if (isPen) updatePen(event) else clearPen()
      }
      MotionEvent.ACTION_MOVE -> if (penDown) updatePen(event)
      MotionEvent.ACTION_CANCEL -> {
        if (penDown) penCancelledAt = SystemClock.uptimeMillis()
        clearPen()
      }
      MotionEvent.ACTION_UP -> clearPen()
    }
  }

  fun trackHover(event: MotionEvent) {
    if (!tablet || !event.isPen() || penDown) return
    when (event.actionMasked) {
      MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> updatePen(event)
      MotionEvent.ACTION_HOVER_EXIT -> clearPen()
    }
  }

  private fun MotionEvent.isPen(): Boolean =
    getToolType(0) == MotionEvent.TOOL_TYPE_STYLUS || getToolType(0) == MotionEvent.TOOL_TYPE_ERASER

  private fun penJustCancelled(): Boolean = penCancelledAt >= SystemClock.uptimeMillis() - 250

  private fun updatePen(event: MotionEvent) {
    penPoint = event.rawX to event.rawY
    updateExclusions()
  }

  fun clearPen() {
    penDown = false
    if (penPoint == null) return
    penPoint = null
    updateExclusions()
  }

  private fun updateExclusions() {
    if (!tablet || Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
    val view = webView ?: return
    if (view.width == 0 || view.height == 0) return
    val insets = lastInsets?.getInsets(WindowInsetsCompat.Type.systemGestures()) ?: return
    val leftEdge = insets.left.coerceIn(0, view.width)
    val rightEdge = view.width - insets.right.coerceIn(0, view.width)
    val density = activity.resources.displayMetrics.density
    val maxHeight = (200 * density).toInt()
    val regions = mutableListOf<Rect>()
    var leftBudget = maxHeight
    var rightBudget = maxHeight
    fun add(left: Int, top: Int, right: Int, bottom: Int) {
      val y = top.coerceIn(0, view.height)
      val height = bottom.coerceIn(0, view.height) - y
      if (height <= 0 || right <= left) return
      val l = left.coerceIn(0, view.width)
      val r = right.coerceIn(0, view.width)
      if (l < leftEdge && leftBudget > 0) {
        val amount = minOf(height, leftBudget)
        regions.add(Rect(l, y, minOf(r, leftEdge), y + amount))
        leftBudget -= amount
      }
      if (r > rightEdge && rightBudget > 0) {
        val amount = minOf(height, rightBudget)
        regions.add(Rect(maxOf(l, rightEdge), y, r, y + amount))
        rightBudget -= amount
      }
    }

    // Follow the nib instead of reserving the full PDF edge. Hover prepares
    // the region before contact on pens that report proximity.
    penPoint?.let { (screenX, screenY) ->
      val origin = IntArray(2)
      view.getLocationOnScreen(origin)
      val x = (screenX - origin[0]).roundToInt()
      val y = (screenY - origin[1]).roundToInt()
      val reach = (28 * density).roundToInt()
      val radius = (56 * density).roundToInt()
      if (x < leftEdge + reach) add(0, y - radius, leftEdge, y + radius)
      if (x > rightEdge - reach) add(rightEdge, y - radius, view.width, y + radius)
    }
    if (viewportWidth > 0f) {
      val scale = view.width / viewportWidth
      for (handle in handleRegions) {
        if (handle.isEmpty) continue
        add(
          (handle.left * scale).roundToInt(), (handle.top * scale).roundToInt(),
          (handle.right * scale).roundToInt(), (handle.bottom * scale).roundToInt(),
        )
      }
    }
    if (view.systemGestureExclusionRects != regions) view.systemGestureExclusionRects = regions
  }
}
