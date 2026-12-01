package app.weiwan.player

import android.Manifest
import android.app.NativeActivity
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import android.window.OnBackInvokedDispatcher
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import java.util.concurrent.Executors

class PlayerActivity : NativeActivity() {
    private lateinit var connection: ListenableFuture<MediaController>
    private var controller: MediaController? = null
    private var pendingIndex: Int? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= 30) window.setDecorFitsSystemWindows(false)
        // Slint 1.19 forwards predictive back directly to Key.Back starting with API 34.
        if (Build.VERSION.SDK_INT == 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT) { Native.back() }
        }
        val token = SessionToken(this, ComponentName(this, PlaybackService::class.java))
        connection = MediaController.Builder(this, token).buildAsync()
        connection.addListener({
            if (isDestroyed || isFinishing || connection.isCancelled) return@addListener
            controller = runCatching { connection.get() }.getOrNull()
            pendingIndex?.let { select(it) }
            pendingIndex = null
        }, { work -> runOnUiThread(work) })
    }

    override fun onResume() {
        super.onResume()
        syncConfiguration()
    }

    override fun onStart() {
        super.onStart()
        Native.visible(true)
    }

    override fun onStop() {
        Native.visible(false)
        super.onStop()
    }

    override fun onConfigurationChanged(config: Configuration) {
        super.onConfigurationChanged(config)
        syncConfiguration()
    }

    @Deprecated("Used before Android 13")
    override fun onBackPressed() = Native.back()

    private fun granted(): Boolean = if (Build.VERSION.SDK_INT >= 30) Environment.isExternalStorageManager()
        else checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED

    private fun syncConfiguration() {
        val config = resources.configuration
        val dark = config.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        if (Native.state(granted(), dark, config.fontScale)) scan()
    }

    private fun scan() {
        val storage = Environment.getExternalStorageDirectory().absolutePath
        scanner.execute { Native.scan(storage) }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<String>, results: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, results)
        syncConfiguration()
    }

    // Called by Slint on its native activity thread.
    fun command(name: String, index: Int) = runOnUiThread {
        when (name) {
            "grant" -> if (Build.VERSION.SDK_INT >= 30) {
                val appSettings = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                    Uri.parse("package:$packageName"))
                try { startActivity(appSettings) } catch (_: ActivityNotFoundException) {
                    startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
                }
            } else requestPermissions(arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE), 1)
            "scan" -> if (granted()) scan() else syncConfiguration()
            "select" -> if (granted()) {
                if (controller == null) pendingIndex = index else select(index)
            } else syncConfiguration()
            "toggle" -> controller?.let { if (it.playWhenReady) it.pause() else it.play() }
            "next" -> controller?.seekToNextMediaItem()
            "previous" -> controller?.seekToPreviousMediaItem()
            "finish" -> finish()
        }
    }

    private fun select(index: Int) {
        val arguments = Bundle().apply {
            putInt("index", index)
            if (BuildConfig.M0_PROBE) {
                putInt("stressSize", intent.getIntExtra("m0.queueSize", 0))
                putBoolean("full", intent.getBooleanExtra("m0.fullMirror", false))
            }
        }
        controller?.sendCustomCommand(PlaybackService.selectLibrary, arguments)
    }

    override fun onDestroy() {
        MediaController.releaseFuture(connection)
        controller = null
        super.onDestroy()
    }

    companion object {
        private val scanner = Executors.newSingleThreadExecutor()
    }
}
