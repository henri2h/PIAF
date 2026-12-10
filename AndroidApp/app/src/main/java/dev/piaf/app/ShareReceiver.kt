package dev.piaf.app

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import android.util.Log

/**
 * Content shared to PIAF from other apps (`ACTION_SEND` / `ACTION_SEND_MULTIPLE`):
 * the text, then each file's bytes go to Rust, which asks which room to send
 * them to. `MainActivity` is `singleTask`, so a share reaches the running app
 * (a second activity in the process could not start its event loop).
 */
object ShareReceiver {
    private const val TAG = "PiafShare"
    /** As for picked attachments: Matrix servers rarely take more. */
    private const val MAX_BYTES = 100L * 1024 * 1024

    /** From `onCreate` / `onNewIntent`; `true` when the intent was a share. */
    fun handle(a: Activity, intent: Intent?): Boolean {
        val action = intent?.action ?: return false
        if (action != Intent.ACTION_SEND && action != Intent.ACTION_SEND_MULTIPLE) return false
        if (!PushReceiver.NativeBridge.tryLoad()) return true
        val text = sharedText(intent)
        val uris = streams(intent, action)
        // Handled once: the activity can be recreated with the same intent.
        intent.action = null
        Thread {
            nativeShareBegin(text)
            for (uri in uris) {
                try {
                    read(a, uri)
                } catch (e: Exception) {
                    Log.w(TAG, "could not read a shared file: $e")
                }
            }
            nativeShareDone()
        }.start()
        return true
    }

    /** The text, with the subject in front when it adds something (a page title before its link). */
    private fun sharedText(intent: Intent): String? {
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.trim()
        val subject = intent.getStringExtra(Intent.EXTRA_SUBJECT)?.trim()
        return when {
            text.isNullOrEmpty() -> null
            subject.isNullOrEmpty() || text.contains(subject) -> text
            else -> "$subject\n$text"
        }
    }

    private fun streams(intent: Intent, action: String): List<Uri> {
        if (action == Intent.ACTION_SEND_MULTIPLE) {
            val list = if (Build.VERSION.SDK_INT >= 33) {
                intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
            } else {
                @Suppress("DEPRECATION")
                intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)
            }
            return list.orEmpty()
        }
        val uri = if (Build.VERSION.SDK_INT >= 33) {
            intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
        }
        return listOfNotNull(uri)
    }

    private fun read(a: Activity, uri: Uri) {
        val resolver = a.contentResolver
        var name = uri.lastPathSegment ?: "attachment"
        var size = -1L
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)
            ?.use { cursor ->
                if (cursor.moveToFirst()) {
                    cursor.getString(0)?.let { name = it }
                    if (!cursor.isNull(1)) size = cursor.getLong(1)
                }
            }
        if (size > MAX_BYTES) {
            Log.w(TAG, "shared file too large: $size bytes")
            return
        }
        val mime = resolver.getType(uri) ?: "application/octet-stream"
        val bytes = resolver.openInputStream(uri)?.use { it.readBytes() } ?: return
        if (bytes.size > MAX_BYTES) {
            Log.w(TAG, "shared file too large: ${bytes.size} bytes")
            return
        }
        nativeShareFile(name, mime, bytes)
    }

    @JvmStatic external fun nativeShareBegin(text: String?)
    @JvmStatic external fun nativeShareFile(name: String, mime: String, bytes: ByteArray)
    @JvmStatic external fun nativeShareDone()
}
