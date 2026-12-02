package app.weiwan.player

import android.Manifest
import android.app.AlertDialog
import android.app.NativeActivity
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Intent
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.window.OnBackInvokedDispatcher
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import java.io.File
import java.util.concurrent.Executors

class PlayerActivity : NativeActivity() {
    private var connection: ListenableFuture<MediaController>? = null
    private var controller: MediaController? = null
    private val pending = mutableListOf<Pair<String, Long>>()
    private var documentAction: String? = null
    private val ready
        get() = (application as PlayerApplication).libraryError == null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (!ready) {
            AlertDialog.Builder(this)
                .setTitle("无法打开音乐库")
                .setMessage((application as PlayerApplication).libraryError)
                .setPositiveButton("关闭") { _, _ -> finish() }
                .setCancelable(false)
                .show()
            return
        }
        documentAction = savedInstanceState?.getString("document")
        volumeControlStream = android.media.AudioManager.STREAM_MUSIC
        if (Build.VERSION.SDK_INT >= 30) window.setDecorFitsSystemWindows(false)
        if (Build.VERSION.SDK_INT == 33)
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT
            ) {
                Native.back()
            }
        val future =
            MediaController.Builder(
                    this,
                    SessionToken(this, ComponentName(this, PlaybackService::class.java)),
                )
                .buildAsync()
        connection = future
        future.addListener(
            {
                if (isDestroyed || isFinishing || future.isCancelled) return@addListener
                controller = runCatching { future.get() }.getOrNull()
                if (controller == null) Native.note("无法连接播放服务")
                else pending.forEach { (name, value) -> transport(name, value) }
                pending.clear()
                sample()
            },
            { task -> runOnUiThread(task) },
        )
    }

    override fun onStart() {
        super.onStart()
        visibleActivity = this
        if (ready) Native.visible(true)
    }

    private fun sample() {
        controller?.sendCustomCommand(
            PlaybackService.sync,
            Bundle().apply { putString("mode", "sample") },
        )
    }

    override fun onResume() {
        super.onResume()
        if (ready) {
            syncConfiguration()
            sample()
        }
    }

    override fun onStop() {
        if (visibleActivity === this) {
            visibleActivity = null
            if (ready) {
                Native.visible(false)
                sample()
                Native.save()
            }
        }
        super.onStop()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (ready) syncConfiguration()
    }

    @Deprecated("Used on Android 8–12")
    override fun onBackPressed() {
        if (ready) Native.back() else super.onBackPressed()
    }

    private fun granted() = (application as PlayerApplication).storageGranted()

    private fun syncConfiguration() {
        val allowed = granted()
        if (!allowed) controller?.pause()
        (application as PlayerApplication).syncConfiguration(allowed)
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<String>,
        results: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, results)
        if (ready) syncConfiguration()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString("document", documentAction)
    }

    override fun onDestroy() {
        connection?.let { MediaController.releaseFuture(it) }
        controller = null
        super.onDestroy()
    }

    fun command(name: String, value: Long) = runOnUiThread {
        when {
            name == "grant" ->
                if (Build.VERSION.SDK_INT >= 30) {
                    try {
                        startActivity(
                            Intent(
                                Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                                Uri.parse("package:$packageName"),
                            )
                        )
                    } catch (_: ActivityNotFoundException) {
                        startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
                    }
                } else if (
                    !shouldShowRequestPermissionRationale(
                        Manifest.permission.READ_EXTERNAL_STORAGE
                    ) && getPreferences(MODE_PRIVATE).getBoolean("requested", false) && !granted()
                ) {
                    startActivity(
                        Intent(
                            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.parse("package:$packageName"),
                        )
                    )
                } else {
                    getPreferences(MODE_PRIVATE).edit().putBoolean("requested", true).apply()
                    requestPermissions(arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE), 1)
                }
            name == "background" -> moveTaskToBack(true)
            name == "homepage" ->
                runCatching {
                    startActivity(
                        Intent(Intent.ACTION_VIEW, Uri.parse("https://github.com/Loremmlel/WeiWan"))
                    )
                }
            name.startsWith("read-") || name.startsWith("write-") -> document(name)
            else -> if (controller == null) pending.add(name to value) else transport(name, value)
        }
    }

    private fun transport(name: String, value: Long) {
        val p = controller ?: return
        if (!granted() && name != "restore") {
            syncConfiguration()
            return
        }
        when (name) {
            "toggle" ->
                if (p.playWhenReady && p.playbackState != Player.STATE_ENDED) p.pause()
                else {
                    if (p.playbackState == Player.STATE_ENDED) p.seekToDefaultPosition()
                    if (p.playbackState == Player.STATE_IDLE) p.prepare()
                    p.play()
                }
            "seek" -> p.seekTo(value)
            "next" -> p.seekToNext()
            "previous" -> p.seekToPrevious()
            "sync",
            "keep",
            "paused",
            "restore" ->
                p.sendCustomCommand(
                    PlaybackService.sync,
                    Bundle().apply {
                        putString("mode", name)
                        putLong("version", value)
                    },
                )
        }
    }

    private fun document(action: String) {
        val writing = action.startsWith("write-")
        val intent =
            Intent(if (writing) Intent.ACTION_CREATE_DOCUMENT else Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
        intent.type =
            when (action.substringBefore('/').substringAfter('-')) {
                "cover",
                "album-cover" -> "image/*"
                "backup" -> if (writing) "application/json" else "*/*"
                else -> "*/*"
            }
        if (writing)
            intent.putExtra(
                Intent.EXTRA_TITLE,
                when (action) {
                    "write-backup" -> "Weiwan.json"
                    "write-list" -> "Weiwan.m3u8"
                    else -> "Weiwan.log"
                },
            )
        documentAction = action
        try {
            startActivityForResult(intent, 7)
        } catch (_: ActivityNotFoundException) {
            documentAction = null
            Native.note("系统文件选择器不可用")
        }
    }

    @Deprecated("NativeActivity document result")
    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        super.onActivityResult(request, result, data)
        if (request != 7) return
        val action = documentAction ?: return
        documentAction = null
        val uri = data?.data
        if (result != RESULT_OK || uri == null) {
            if (action.startsWith("write-")) File(cacheDir, "exchange").delete()
            Native.document(action, "")
            return
        }
        files.execute {
            val staging = File(cacheDir, "exchange")
            runCatching {
                if (action.startsWith("write-")) {
                    contentResolver.openOutputStream(uri, "wt")!!.use { output ->
                        staging.inputStream().use { it.copyTo(output) }
                    }
                    staging.delete()
                    Native.note("已导出")
                } else {
                    val input = File.createTempFile("import-", ".bin", cacheDir)
                    try {
                        contentResolver.openInputStream(uri)!!.use { stream ->
                            input.outputStream().use { stream.copyTo(it) }
                        }
                    } catch (e: Exception) {
                        input.delete()
                        throw e
                    }
                    Native.document(action, input.absolutePath)
                }
            }
                .onFailure { Native.note("无法读取或写入所选文件") }
        }
    }

    companion object {
        var visibleActivity: PlayerActivity? = null
            private set

        private val files = Executors.newSingleThreadExecutor()
    }
}
