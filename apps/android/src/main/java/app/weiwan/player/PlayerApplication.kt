package app.weiwan.player

import android.Manifest
import android.app.Application
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Build
import android.os.Environment
import android.provider.Settings

class PlayerApplication : Application() {
    var libraryError: String? = null
        private set

    fun storageGranted() =
        if (Build.VERSION.SDK_INT >= 30) Environment.isExternalStorageManager()
        else
            checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE) ==
                PackageManager.PERMISSION_GRANTED

    fun syncConfiguration(allowed: Boolean) {
        val config = resources.configuration
        Native.state(
            allowed,
            config.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES,
            config.fontScale,
            Settings.Global.getFloat(
                contentResolver,
                Settings.Global.ANIMATOR_DURATION_SCALE,
                1f,
            ) == 0f,
        )
    }

    override fun onCreate() {
        super.onCreate()
        libraryError =
            Native.initialize(
                filesDir.absolutePath,
                Environment.getExternalStorageDirectory().absolutePath,
            )
    }
}
