package dev.piaf.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat

/**
 * The background connection, for phones without a UnifiedPush distributor:
 * a foreground service (its permanent notification) keeps the process, and
 * so the sync, alive. The sync's new messages notify like pushes
 * (`utils/push/sync_notify.rs`). Like Signal without Play services.
 *
 * Sticky: when the activity ends the process (`MainActivity.onDestroy`), the
 * system starts the service again in a new process, which syncs without UI.
 */
class BackgroundSyncService : Service() {

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val type = if (Build.VERSION.SDK_INT >= 34) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_REMOTE_MESSAGING
        } else 0
        try {
            ServiceCompat.startForeground(this, NOTIFICATION_ID, notification(this), type)
        } catch (e: Exception) {
            // Not allowed from here (background start restrictions): give up
            // until the next launch.
            Log.w(TAG, "could not start the background connection: $e")
            stopSelf()
            return START_NOT_STICKY
        }
        if (!enabled(this)) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (PushReceiver.NativeBridge.tryLoad()) {
            PushReceiver.NativeBridge.nativeStartBackgroundSync(applicationContext, filesDir.absolutePath)
            PushReceiver.NativeBridge.nativeSetAppVisible(MainActivity.visible)
        }
        return START_STICKY
    }

    companion object {
        private const val TAG = "PiafBackgroundSync"
        private const val CHANNEL_ID = "piaf_background"
        private const val NOTIFICATION_ID = 0x5157
        private const val PREFS = "piaf_background_sync"
        private const val KEY_ENABLED = "enabled"

        /** Whether the background connection should run (no distributor, an account signed in). */
        fun enabled(context: Context): Boolean =
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean(KEY_ENABLED, false) &&
                Accounts.ids(context).isNotEmpty()

        /** No distributor: runs the background connection (from the activity, in the foreground). */
        fun enable(context: Context) {
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
                .putBoolean(KEY_ENABLED, true).apply()
            start(context)
        }

        /** A distributor delivers pushes: no background connection. */
        fun disable(context: Context) {
            val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            if (!prefs.getBoolean(KEY_ENABLED, false)) return
            prefs.edit().putBoolean(KEY_ENABLED, false).apply()
            if (PushReceiver.NativeBridge.tryLoad()) PushReceiver.NativeBridge.nativeStopBackgroundSync()
            context.stopService(Intent(context, BackgroundSyncService::class.java))
        }

        fun start(context: Context) {
            if (!enabled(context)) return
            try {
                context.startForegroundService(Intent(context, BackgroundSyncService::class.java))
            } catch (e: Exception) {
                Log.w(TAG, "could not start the background connection: $e")
            }
        }

        private fun notification(context: Context): Notification {
            val nm = context.getSystemService(NotificationManager::class.java)
            if (nm.getNotificationChannel(CHANNEL_ID) == null) {
                nm.createNotificationChannel(
                    NotificationChannel(CHANNEL_ID, "Background connection", NotificationManager.IMPORTANCE_MIN)
                        .apply {
                            description = "Keeps PIAF connected to receive messages when no push " +
                                "service (UnifiedPush distributor) is installed"
                            setShowBadge(false)
                        }
                )
            }
            val open = PendingIntent.getActivity(
                context, NOTIFICATION_ID,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE,
            )
            return NotificationCompat.Builder(context, CHANNEL_ID)
                .setSmallIcon(R.drawable.ic_notification)
                .setContentTitle("Connected to receive messages")
                .setContentText("No push service installed: PIAF stays connected in the background")
                .setOngoing(true)
                .setShowWhen(false)
                .setSilent(true)
                .setPriority(NotificationCompat.PRIORITY_MIN)
                .setCategory(NotificationCompat.CATEGORY_SERVICE)
                .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
                .setContentIntent(open)
                .build()
        }
    }
}

/** Starts the background connection again after a reboot or an app update. */
class BackgroundSyncBootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED ->
                BackgroundSyncService.start(context)
        }
    }
}
