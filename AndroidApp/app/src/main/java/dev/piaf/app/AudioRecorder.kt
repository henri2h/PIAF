package dev.piaf.app

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.media.MediaRecorder
import android.os.SystemClock
import android.util.Log
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import java.io.File
import java.lang.ref.WeakReference

/**
 * Records voice messages: AAC in MPEG-4, mono, 48 kHz, ~64 kbps, into the
 * app cache. Rust calls [start], then [stop] and reads [durationMs] and
 * [amplitudes] (sampled every ~100 ms) of the clip just stopped.
 */
object AudioRecorder {
    private const val TAG = "PiafAudio"
    private const val REQUEST = 4711

    private val lock = Any()
    private var activity = WeakReference<Activity>(null)
    private var recorder: MediaRecorder? = null
    private var file: File? = null
    private var startedAt = 0L
    private var amplitudes = ArrayList<Int>()
    private var lastDuration = 0L
    private var lastAmplitudes = IntArray(0)

    fun attach(a: Activity) {
        activity = WeakReference(a)
    }

    /** `false` without the microphone permission (then asked for) or when recording failed. */
    @JvmStatic
    fun start(): Boolean = synchronized(lock) {
        val a = activity.get() ?: return false
        if (ContextCompat.checkSelfPermission(a, Manifest.permission.RECORD_AUDIO)
            != PackageManager.PERMISSION_GRANTED
        ) {
            a.runOnUiThread {
                ActivityCompat.requestPermissions(a, arrayOf(Manifest.permission.RECORD_AUDIO), REQUEST)
            }
            return false
        }
        discard()
        val dir = File(a.cacheDir, "voice").apply { mkdirs() }
        val out = File(dir, "voice-${System.currentTimeMillis()}.m4a")
        val r = MediaRecorder(a)
        try {
            r.setAudioSource(MediaRecorder.AudioSource.MIC)
            r.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4)
            r.setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
            r.setAudioChannels(1)
            r.setAudioSamplingRate(48_000)
            r.setAudioEncodingBitRate(64_000)
            r.setOutputFile(out.path)
            r.prepare()
            r.start()
        } catch (e: Exception) {
            Log.w(TAG, "could not start recording: $e")
            r.release()
            out.delete()
            return false
        }
        recorder = r
        file = out
        startedAt = SystemClock.elapsedRealtime()
        val samples = ArrayList<Int>()
        amplitudes = samples
        Thread {
            while (true) {
                try {
                    Thread.sleep(100)
                } catch (_: InterruptedException) {
                    return@Thread
                }
                synchronized(lock) {
                    if (recorder !== r) return@Thread
                    samples.add(try { r.maxAmplitude } catch (_: Exception) { 0 })
                }
            }
        }.start()
        true
    }

    /** The recorded file's path; `null` when cancelled or nothing was recorded. */
    @JvmStatic
    fun stop(cancel: Boolean): String? = synchronized(lock) {
        val r = recorder ?: return null
        val out = file
        recorder = null
        file = null
        lastDuration = SystemClock.elapsedRealtime() - startedAt
        lastAmplitudes = amplitudes.toIntArray()
        val ok = try {
            r.stop()
            true
        } catch (e: RuntimeException) {
            // Stopped before any audio was written.
            Log.w(TAG, "nothing recorded: $e")
            false
        } finally {
            r.release()
        }
        if (!ok || cancel) {
            out?.delete()
            return null
        }
        out?.path
    }

    @JvmStatic
    fun durationMs(): Long = synchronized(lock) { lastDuration }

    @JvmStatic
    fun amplitudes(): IntArray = synchronized(lock) { lastAmplitudes }

    private fun discard() {
        recorder?.let {
            try { it.stop() } catch (_: RuntimeException) {}
            it.release()
        }
        recorder = null
        file?.delete()
        file = null
    }
}
