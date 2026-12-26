package io.github.miforge.mitool

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbManager
import android.os.Build

class UsbHelper(private val context: Context) {
    private val usbManager = context.getSystemService(Context.USB_SERVICE) as UsbManager
    private var currentConnection: UsbDeviceConnection? = null
    private val permissionAction = "${context.packageName}.USB_PERMISSION"

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(ctx: Context?, intent: Intent?) {
            if (intent?.action == permissionAction) {
                val device: UsbDevice? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(UsbManager.EXTRA_DEVICE, UsbDevice::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra(UsbManager.EXTRA_DEVICE)
                }
                val granted = intent.getBooleanExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false)
                if (granted && device != null) {
                    currentConnection?.close()
                    currentConnection = usbManager.openDevice(device)
                }
            }
        }
    }

    fun register() {
        val filter = IntentFilter(permissionAction)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            context.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            context.registerReceiver(receiver, filter)
        }
    }

    fun unregister() {
        currentConnection?.close()
        currentConnection = null
        try {
            context.unregisterReceiver(receiver)
        } catch (_: IllegalArgumentException) {
        }
    }

    fun findTargetDevice(): UsbDevice? {
        for (device in usbManager.deviceList.values) {
            if (device.vendorId == 0x2717 || device.vendorId == 0x05C6 || device.vendorId == 0x18D1) {
                return device
            }
            for (i in 0 until device.interfaceCount) {
                val intf = device.getInterface(i)
                if (intf.interfaceClass == 0xFF && intf.interfaceSubclass == 0x42) {
                    return device
                }
            }
        }
        return null
    }

    fun requestAndOpenFirstDeviceFd(): Int {
        val device = findTargetDevice() ?: return -1
        if (usbManager.hasPermission(device)) {
            currentConnection?.close()
            currentConnection = usbManager.openDevice(device)
            return currentConnection?.fileDescriptor ?: -1
        }
        val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            PendingIntent.FLAG_MUTABLE
        } else {
            0
        }
        val permIntent = Intent(permissionAction).setPackage(context.packageName)
        val pi = PendingIntent.getBroadcast(context, 0, permIntent, flags)
        usbManager.requestPermission(device, pi)
        return -1
    }
}
