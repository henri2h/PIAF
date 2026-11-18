package dev.piaf.app

import android.app.Activity
import android.media.AudioAttributes
import android.media.MediaPlayer
import android.util.Log
import java.io.File
import java.lang.ref.WeakReference

/**
 * Plays voice / audio messages, one clip app-wide: [play] replaces the clip
 * loaded. Rust polls [state] while it plays.
 */
object AudioPlayer {
    private const val TAG = "PiafAudio"

    private val lock = Any()
    private var activity = WeakReference<Activity>(null)
    private var player: MediaPlayer? = null

    fun attach(a: Activity) {
        activity = WeakReference(a)
    }

    /** Loads `bytes` (written to the cache) and plays from `positionMs`. */
    @JvmStatic
    fun play(key: String, bytes: ByteArray, positionMs: Int): Boolean = synchronized(lock) {
        release()
        val a = activity.get() ?: return false
        val dir = File(a.cacheDir, "voice").apply { mkdirs() }
        val f = File(dir, "playing")
        val p = MediaPlayer()
        try {
            f.writeBytes(bytes)
            p.setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .build()
            )
            p.setDataSource(f.path)
            p.prepare()
            if (positionMs > 0) p.seekTo(positionMs)
            p.start()
        } catch (e: Exception) {
            Log.w(TAG, "could not play $key: $e")
            p.release()
            return false
        }
        player = p
        true
    }

    /** Plays the loaded clip again, from `positionMs` unless negative. */
    @JvmStatic
    fun resume(positionMs: Int): Boolean = synchronized(lock) {
        val p = player ?: return false
        try {
            if (positionMs >= 0) p.seekTo(positionMs)
            p.start()
            true
        } catch (e: IllegalStateException) {
            Log.w(TAG, "could not resume: $e")
            false
        }
    }

    @JvmStatic
    fun pause() {
        synchronized(lock) {
            try { player?.takeIf { it.isPlaying }?.pause() } catch (_: IllegalStateException) {}
        }
    }

    @JvmStatic
    fun seek(positionMs: Int) {
        synchronized(lock) {
            try { player?.seekTo(positionMs) } catch (_: IllegalStateException) {}
        }
    }

    /** `[position ms, duration ms, playing (0 / 1)]`. */
    @JvmStatic
    fun state(): IntArray = synchronized(lock) {
        val p = player ?: return intArrayOf(0, 0, 0)
        try {
            intArrayOf(p.currentPosition, p.duration, if (p.isPlaying) 1 else 0)
        } catch (_: IllegalStateException) {
            intArrayOf(0, 0, 0)
        }
    }

    private fun release() {
        player?.release()
        player = null
    }
}
