package io.github.miforge.mitool

import android.app.NativeActivity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.PowerManager

class MainActivity : NativeActivity() {
    companion object {
        init {
            System.loadLibrary("mitool_app")
        }
    }

    private lateinit var usbHelper: UsbHelper
    private var wakeLock: PowerManager.WakeLock? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        usbHelper = UsbHelper(this)
        usbHelper.register()
    }

    override fun onDestroy() {
        releaseWakeLock()
        usbHelper.unregister()
        super.onDestroy()
    }

    @Suppress("unused")
    fun openUrl(url: String) {
        runOnUiThread {
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url))
            startActivity(intent)
        }
    }

    @Suppress("unused")
    fun acquireWakeLock() {
        if (wakeLock?.isHeld == true) return
        val pm = getSystemService(POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "MiToolRS::Operation")
        wakeLock?.acquire(60 * 60 * 1000L)
    }

    @Suppress("unused")
    fun releaseWakeLock() {
        if (wakeLock?.isHeld == true) {
            wakeLock?.release()
        }
        wakeLock = null
    }

    @Suppress("unused")
    fun getUsbDeviceFd(): Int {
        return usbHelper.requestAndOpenFirstDeviceFd()
    }

    @Suppress("unused")
    fun getFilesDirPath(): String {
        return filesDir.absolutePath
    }
}
