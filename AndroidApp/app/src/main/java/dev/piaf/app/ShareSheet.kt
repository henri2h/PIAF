package dev.piaf.app

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.core.content.FileProvider
import java.io.File
import java.lang.ref.WeakReference

/** The system share sheet for a file Rust hands over (e.g. the viewer's image). */
object ShareSheet {
    private const val TAG = "PiafShare"
    private var activity = WeakReference<Activity>(null)
    private val main = Handler(Looper.getMainLooper())

    fun attach(a: Activity) {
        activity = WeakReference(a)
    }

    /** Writes `bytes` to the cache as `name` and offers it to other apps. Returns nothing: Rust looks up `(..)V`. */
    @JvmStatic
    fun share(name: String, mime: String, bytes: ByteArray) {
        val a = activity.get() ?: return
        Thread {
            try {
                val dir = File(a.cacheDir, "share").apply { mkdirs() }
                // One shared file at a time: older ones are no longer needed.
                dir.listFiles()?.forEach { it.delete() }
                val file = File(dir, name.ifBlank { "image" })
                file.writeBytes(bytes)
                val uri = FileProvider.getUriForFile(a, "${a.packageName}.fileprovider", file)
                val send = Intent(Intent.ACTION_SEND)
                    .setType(mime)
                    .putExtra(Intent.EXTRA_STREAM, uri)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                main.post {
                    a.startActivity(Intent.createChooser(send, null))
                }
            } catch (e: Exception) {
                Log.w(TAG, "could not share: $e")
            }
        }.start()
    }

    /** Writes `bytes` to the cache as `name` and opens it in the app the system picks for `mime` (a video player…); the share sheet when none takes it. */
    @JvmStatic
    fun open(name: String, mime: String, bytes: ByteArray) {
        val a = activity.get() ?: return
        Thread {
            try {
                val dir = File(a.cacheDir, "share").apply { mkdirs() }
                dir.listFiles()?.forEach { it.delete() }
                val file = File(dir, name.ifBlank { "file" })
                file.writeBytes(bytes)
                val uri = FileProvider.getUriForFile(a, "${a.packageName}.fileprovider", file)
                val view = Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, mime)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                main.post {
                    try {
                        a.startActivity(view)
                    } catch (e: android.content.ActivityNotFoundException) {
                        val send = Intent(Intent.ACTION_SEND)
                            .setType(mime)
                            .putExtra(Intent.EXTRA_STREAM, uri)
                            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        a.startActivity(Intent.createChooser(send, null))
                    }
                }
            } catch (e: Exception) {
                Log.w(TAG, "could not open: $e")
            }
        }.start()
    }

    private val staged = ArrayList<Uri>()
    private var stagedMime: String? = null

    /** Starts a share of several files: `add` each one, then `finish`. Call off the main thread. */
    @JvmStatic
    fun begin() {
        val a = activity.get() ?: return
        synchronized(staged) {
            staged.clear()
            stagedMime = null
            File(a.cacheDir, "share").apply { mkdirs() }.listFiles()?.forEach { it.delete() }
        }
    }

    /** Writes `bytes` to the cache as `name` and queues it for `finish`. */
    @JvmStatic
    fun add(name: String, mime: String, bytes: ByteArray) {
        val a = activity.get() ?: return
        try {
            // Numbered: several images often share a name ("image.jpg").
            val index = synchronized(staged) { staged.size }
            val file = File(File(a.cacheDir, "share").apply { mkdirs() }, "${index}_${name.ifBlank { "image" }}")
            file.writeBytes(bytes)
            val uri = FileProvider.getUriForFile(a, "${a.packageName}.fileprovider", file)
            synchronized(staged) {
                staged.add(uri)
                // One type for all: the first's, or its family when they differ.
                stagedMime = when (val m = stagedMime) {
                    null -> mime
                    mime -> m
                    else -> m.substringBefore('/') + "/*"
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "could not stage $name: $e")
        }
    }

    /** Offers the files added since `begin`. */
    @JvmStatic
    fun finish() {
        val a = activity.get() ?: return
        val (uris, mime) = synchronized(staged) { ArrayList(staged) to (stagedMime ?: "*/*") }
        if (uris.isEmpty()) return
        val send = if (uris.size == 1) {
            Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uris[0])
        } else {
            Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
        }
        send.setType(mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        main.post { a.startActivity(Intent.createChooser(send, null)) }
    }

    /** Offers `text` (plain text) to other apps. */
    @JvmStatic
    fun shareText(text: String) {
        val a = activity.get() ?: return
        val send = Intent(Intent.ACTION_SEND)
            .setType("text/plain")
            .putExtra(Intent.EXTRA_TEXT, text)
        main.post {
            try {
                a.startActivity(Intent.createChooser(send, null))
            } catch (e: Exception) {
                Log.w(TAG, "could not share text: $e")
            }
        }
    }
}
