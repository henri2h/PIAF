package dev.piaf.app

import android.Manifest
import android.annotation.SuppressLint
import android.app.NativeActivity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import org.unifiedpush.android.connector.UnifiedPush

class MainActivity : NativeActivity() {

    companion object {
        const val EXTRA_ROOM_ID = "room_id"
        const val EXTRA_ACCOUNT = "account"

        /** The activity is on screen (between onStart and onStop). */
        @Volatile
        var visible = false
            private set

        /** The account of a notification's intent; the active one for those posted before accounts. */
        fun accountOf(context: android.content.Context, intent: Intent): String? =
            intent.getStringExtra(EXTRA_ACCOUNT) ?: Accounts.active(context)
    }

    private fun findNativeSurfaceView(view: View): View? {
        if (view is SurfaceView) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) {
                val found = findNativeSurfaceView(view.getChildAt(i))
                if (found != null) return found
            }
        }
        return null
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        // Draw edge to edge on every version and report the insets to the
        // app, which pads itself: NativeActivity never resizes for the keyboard.
        WindowCompat.setDecorFitsSystemWindows(window, false)
        ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { view, insets ->
            reportInsets(insets)
            ViewCompat.onApplyWindowInsets(view, insets)
        }
        // The soft keyboard's editor (see ImeInputView): 1px, never drawn over.
        val ime = ImeInputView(this)
        addContentView(ime, ViewGroup.LayoutParams(1, 1))
        ImeBridge.attach(ime)
        AttachmentPicker.attach(this)
        ShareSheet.attach(this)
        AudioRecorder.attach(this)
        AudioPlayer.attach(this)
        VideoActivity.attach(this)
        if (Build.VERSION.SDK_INT >= 33) registerBackCallback()

        RoomNotifications.ensureChannel(this)
        requestNotificationPermission()
        // The app registers after its first sync response (`sync.rs`); here only
        // when the distributor is new: its answer, handled on the main thread,
        // delayed the first frame by ~25 ms.
        val newDistributor = UnifiedPush.getAckDistributor(this) == null
        UnifiedPush.tryUseCurrentOrDefaultDistributor(this) { success ->
            if (success) {
                if (newDistributor) Accounts.registerPush(this)
                BackgroundSyncService.disable(this)
            } else {
                // No distributor: stay connected instead (permanent notification).
                BackgroundSyncService.enable(this)
            }
        }

        dismissNotificationForIntent(intent)
        ShareReceiver.handle(this, intent)

        window.decorView.post {
            findNativeSurfaceView(window.decorView)?.apply {
                isFocusable = true
                isFocusableInTouchMode = true
                requestFocus()
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        dismissNotificationForIntent(intent)
        ShareReceiver.handle(this, intent)
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (!AttachmentPicker.onResult(requestCode, resultCode, data)) {
            @Suppress("DEPRECATION")
            super.onActivityResult(requestCode, resultCode, data)
        }
    }

    override fun onStart() {
        super.onStart()
        visible = true
        if (PushReceiver.NativeBridge.tryLoad()) PushReceiver.NativeBridge.nativeSetAppVisible(true)
    }

    override fun onStop() {
        visible = false
        if (PushReceiver.NativeBridge.tryLoad()) PushReceiver.NativeBridge.nativeSetAppVisible(false)
        super.onStop()
    }

    override fun onResume() {
        super.onResume()
        Thread { PushReceiver.cancelReadNotifications(this) }.start()
    }

    private fun reportInsets(insets: WindowInsetsCompat) {
        if (!PushReceiver.NativeBridge.tryLoad()) return
        val density = resources.displayMetrics.density
        val bars = insets.getInsets(
            WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
        )
        val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
        PushReceiver.NativeBridge.nativeSetInsets(
            bars.top / density, bars.bottom / density, ime.bottom / density
        )
    }

    /** Launched by tapping a notification: open its room and clear the notification. */
    private fun dismissNotificationForIntent(intent: Intent) {
        val roomId = intent.getStringExtra(EXTRA_ROOM_ID) ?: return
        val account = accountOf(this, intent) ?: return
        // Handle a tap once: the activity can be recreated with the same intent.
        intent.removeExtra(EXTRA_ROOM_ID)
        RoomNotifications.cancel(this, account, roomId)
        if (PushReceiver.NativeBridge.tryLoad()) PushReceiver.NativeBridge.nativeOpenRoom(account, roomId)
    }

    /**
     * Predictive back: the gesture's progress goes to the app, which previews
     * leaving the page; the release goes back. Always registered: at the
     * root, the app shows "Press back again to exit" itself.
     */
    @androidx.annotation.RequiresApi(33)
    private fun registerBackCallback() {
        val priority = android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT
        val callback = if (Build.VERSION.SDK_INT >= 34) {
            object : android.window.OnBackAnimationCallback {
                private var startX = 0f

                override fun onBackStarted(e: android.window.BackEvent) {
                    startX = e.touchX
                    progressed(e)
                }
                override fun onBackProgressed(e: android.window.BackEvent) = progressed(e)
                override fun onBackCancelled() = reportBack(1, 0f, true)
                override fun onBackInvoked() = reportBack(2, 1f, true)

                // The system's progress can stay at 0 (seen on Android 16):
                // also from the finger's travel, full at 40% of the width.
                private fun progressed(e: android.window.BackEvent) {
                    val width = window.decorView.width.coerceAtLeast(1)
                    val travel = kotlin.math.abs(e.touchX - startX) / (width * 0.4f)
                    val progress = maxOf(e.progress, travel.coerceIn(0f, 1f))
                    reportBack(0, progress, e.swipeEdge == android.window.BackEvent.EDGE_LEFT)
                }
            }
        } else {
            android.window.OnBackInvokedCallback { reportBack(2, 1f, true) }
        }
        onBackInvokedDispatcher.registerOnBackInvokedCallback(priority, callback)
        // From now on back comes through the callback; the key event the
        // native window still gets must be ignored, or back runs twice.
        reportBack(3, 0f, true)
    }

    private fun reportBack(phase: Int, progress: Float, fromLeft: Boolean) {
        if (PushReceiver.NativeBridge.tryLoad()) {
            PushReceiver.NativeBridge.nativeBackGesture(phase, progress, fromLeft)
        }
    }

    // Android 12 (no back callback): back arrives as a key event instead.
    @SuppressLint("GestureBackNavigation")
    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        // Back navigation is handled in native code (Freya on_global_key_down → BrowserBack).
        // Suppressing the default Java behavior prevents the activity from finishing
        // before the native layer has a chance to process the key event.
    }

    override fun onDestroy() {
        // winit allows one event loop per process: the next launch must be a
        // fresh process, or it fails to start (RecreationAttempt). Before
        // `super`: NativeActivity's onDestroy waits for `android_main` to
        // return, which winit never does, so the main thread hung there and a
        // relaunch reused the frozen process (the app never started).
        if (isFinishing) android.os.Process.killProcess(android.os.Process.myPid())
        super.onDestroy()
    }

    private fun requestNotificationPermission() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            if (ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS)
                != PackageManager.PERMISSION_GRANTED
            ) {
                ActivityCompat.requestPermissions(
                    this,
                    arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                    0
                )
            }
        }
    }
}
