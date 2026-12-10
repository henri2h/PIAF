package dev.piaf.app

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import androidx.activity.OnBackPressedCallback
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.MediaItem
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.PlayerView
import java.lang.ref.WeakReference

/** Fullscreen streaming video player (Media3 ExoPlayer) for a URL Rust hands over. */
class VideoActivity : AppCompatActivity() {
    private var player: ExoPlayer? = null
    private var view: PlayerView? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val url = intent.getStringExtra(EXTRA_URL)
        if (url == null) {
            finish()
            return
        }
        WindowCompat.setDecorFitsSystemWindows(window, false)
        WindowInsetsControllerCompat(window, window.decorView).let {
            it.hide(WindowInsetsCompat.Type.systemBars())
            it.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        }
        val pv = PlayerView(this).apply { setBackgroundColor(0xFF000000.toInt()) }
        setContentView(pv)
        view = pv
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() = finish()
        })
        // Never logged: the token.
        val token = intent.getStringExtra(EXTRA_TOKEN)
        val http = DefaultHttpDataSource.Factory().apply {
            if (token != null) setDefaultRequestProperties(mapOf("Authorization" to "Bearer $token"))
        }
        val exo = ExoPlayer.Builder(this)
            .setMediaSourceFactory(DefaultMediaSourceFactory(http))
            .build()
        pv.player = exo
        exo.setMediaItem(MediaItem.fromUri(url))
        exo.playWhenReady = true
        exo.prepare()
        player = exo
    }

    override fun onStop() {
        super.onStop()
        release()
    }

    override fun onDestroy() {
        release()
        super.onDestroy()
    }

    private fun release() {
        view?.player = null
        player?.release()
        player = null
    }

    companion object {
        private const val EXTRA_URL = "url"
        private const val EXTRA_TOKEN = "token"
        private var activity = WeakReference<Activity>(null)
        private val main = Handler(Looper.getMainLooper())

        fun attach(a: Activity) {
            activity = WeakReference(a)
        }

        /**
         * A JPEG of the video's first frame, at most 480px on its longest side, read from `url`
         * (only the byte ranges needed); `token` as a bearer header. Null when it can't be read.
         * Blocking: call off the main thread.
         */
        @JvmStatic
        fun frame(url: String, token: String?): ByteArray? {
            val retriever = android.media.MediaMetadataRetriever()
            return try {
                val headers = HashMap<String, String>()
                if (token != null) headers["Authorization"] = "Bearer $token"
                retriever.setDataSource(url, headers)
                val bitmap = retriever.getScaledFrameAtTime(
                    0,
                    android.media.MediaMetadataRetriever.OPTION_CLOSEST_SYNC,
                    480,
                    480,
                ) ?: return null
                val out = java.io.ByteArrayOutputStream()
                bitmap.compress(android.graphics.Bitmap.CompressFormat.JPEG, 80, out)
                bitmap.recycle()
                out.toByteArray()
            } catch (e: Exception) {
                android.util.Log.w("PiafVideo", "no frame: ${e.javaClass.simpleName}")
                null
            } finally {
                retriever.release()
            }
        }

        /** Starts the player on `url` (main thread); `token` is sent as a bearer header. Rust looks up `(..)V`. */
        @JvmStatic
        fun play(url: String, token: String?) {
            val a: Context = activity.get() ?: return
            main.post {
                a.startActivity(
                    Intent(a, VideoActivity::class.java)
                        .putExtra(EXTRA_URL, url)
                        .putExtra(EXTRA_TOKEN, token)
                )
            }
        }
    }
}
