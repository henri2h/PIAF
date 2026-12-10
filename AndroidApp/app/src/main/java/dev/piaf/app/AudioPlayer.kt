package dev.piaf.app

import android.app.Activity
import android.media.AudioAttributes
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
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
    /** Playback speed, app-wide: kept from one clip to the next. */
    private var speed = 1f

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
            applySpeed(p)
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
            applySpeed(p)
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

    /** Sets the playback speed (0.5 to 2), now if playing, else at the next start. */
    @JvmStatic
    fun setSpeed(value: Float) {
        synchronized(lock) {
            speed = value
            // Setting a speed starts a paused player: only while playing.
            player?.takeIf { it.isPlaying }?.let { applySpeed(it) }
        }
    }

    private fun applySpeed(p: MediaPlayer) {
        try {
            p.playbackParams = p.playbackParams.setSpeed(speed)
        } catch (e: Exception) {
            Log.w(TAG, "could not set the speed: $e")
        }
    }

    /**
     * A clip's loudness in `bins` slices (0..1024, the loudest slice 1024):
     * the waveform of audio sent without one. Decodes it all; call off the
     * main thread. `null` if it can't be decoded.
     */
    @JvmStatic
    fun waveform(bytes: ByteArray, bins: Int): IntArray? {
        val a = activity.get() ?: return null
        val f = File.createTempFile("wave", null, a.cacheDir)
        val extractor = MediaExtractor()
        var codec: MediaCodec? = null
        try {
            f.writeBytes(bytes)
            extractor.setDataSource(f.path)
            val track = (0 until extractor.trackCount).firstOrNull {
                extractor.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("audio/") == true
            } ?: return null
            extractor.selectTrack(track)
            val format = extractor.getTrackFormat(track)
            val durationUs = if (format.containsKey(MediaFormat.KEY_DURATION)) format.getLong(MediaFormat.KEY_DURATION) else 0L
            if (durationUs <= 0) return null
            val c = MediaCodec.createDecoderByType(format.getString(MediaFormat.KEY_MIME)!!)
            codec = c
            c.configure(format, null, null, 0)
            c.start()
            val peaks = IntArray(bins)
            val info = MediaCodec.BufferInfo()
            var inputDone = false
            var outputDone = false
            while (!outputDone) {
                if (!inputDone) {
                    val i = c.dequeueInputBuffer(10_000)
                    if (i >= 0) {
                        val buf = c.getInputBuffer(i)!!
                        val n = extractor.readSampleData(buf, 0)
                        if (n < 0) {
                            c.queueInputBuffer(i, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            inputDone = true
                        } else {
                            c.queueInputBuffer(i, 0, n, extractor.sampleTime, 0)
                            extractor.advance()
                        }
                    }
                }
                val o = c.dequeueOutputBuffer(info, 10_000)
                if (o >= 0) {
                    val out = c.getOutputBuffer(o)
                    if (out != null && info.size > 0) {
                        val bin = ((info.presentationTimeUs * bins) / durationUs).toInt().coerceIn(0, bins - 1)
                        val shorts = out.order(java.nio.ByteOrder.nativeOrder()).asShortBuffer()
                        var peak = peaks[bin]
                        // Every 8th sample is plenty for a peak.
                        var k = 0
                        while (k < shorts.remaining()) {
                            val v = kotlin.math.abs(shorts.get(k).toInt())
                            if (v > peak) peak = v
                            k += 8
                        }
                        peaks[bin] = peak
                    }
                    c.releaseOutputBuffer(o, false)
                    if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) outputDone = true
                }
            }
            val max = peaks.maxOrNull()?.takeIf { it > 0 } ?: return null
            return IntArray(bins) { peaks[it] * 1024 / max }
        } catch (e: Exception) {
            Log.w(TAG, "no waveform: $e")
            return null
        } finally {
            try { codec?.stop() } catch (_: Exception) {}
            codec?.release()
            extractor.release()
            f.delete()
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
