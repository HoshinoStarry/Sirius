package host.hoshino.sirius.mobileserver

import android.content.Intent
import android.net.VpnService
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.util.Log
import org.json.JSONObject

class SodVpnService : VpnService() {
    companion object {
        const val ACTION_START = "host.hoshino.sirius.mobileserver.START_VPN"
        const val ACTION_STOP = "host.hoshino.sirius.mobileserver.STOP_VPN"
        @Volatile
        var isRunning: Boolean = false
        @Volatile
        var lastError: String = ""
    }

    private var tunInterface: ParcelFileDescriptor? = null
    @Volatile
    private var lastNotifSnapshot: String? = null
    private val handler = Handler(Looper.getMainLooper())
    private val pollRunnable = object : Runnable {
        override fun run() {
            if (!isRunning) return
            try {
                val raw = SodNative.nativeGetStatusJson()
                val root = JSONObject(raw)
                val tel = root.optJSONObject("telemetry") ?: JSONObject()
                val vpnRunning = root.optBoolean("vpn_running", true)
                val lanEnabled = tel.optBoolean("lan_dns_running", false)
                val lanAddress = "${tel.optString("lan_ip")}:${tel.optInt("lan_dns_port")}"
                val currentAsset = tel.optString("current_asset", "")
                val progress = tel.optDouble("current_asset_progress", 0.0)
                val sourceKind = tel.optString("current_source_kind", "")
                val bytesPerSec = tel.optLong("bytes_per_sec", 0)
                val apiRequests = tel.optLong("api_requests", 0)
                val dnsIntercepted = tel.optLong("dns_intercepted", 0)
                val progressPct = (progress * 100.0).toInt()
                val snapshot = "$vpnRunning|$lanEnabled|$lanAddress|$currentAsset|$progressPct|$sourceKind|$bytesPerSec|$apiRequests|$dnsIntercepted"
                if (snapshot != lastNotifSnapshot) {
                    lastNotifSnapshot = snapshot
                    SodNotificationHelper.update(
                        applicationContext,
                        vpnRunning = vpnRunning,
                        lanEnabled = lanEnabled,
                        lanAddress = lanAddress,
                        currentAsset = currentAsset,
                        progress = progress,
                        sourceKind = sourceKind,
                        bytesPerSec = bytesPerSec,
                        apiRequests = apiRequests,
                        dnsIntercepted = dnsIntercepted,
                    )
                }
            } catch (_: Throwable) {
            }
            handler.postDelayed(this, 1000)
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopVpn()
            return START_NOT_STICKY
        }

        lastNotifSnapshot = null
        startForeground(
            SodNotificationHelper.NOTIF_ID,
            SodNotificationHelper.buildNotification(
                this,
                vpnRunning = true,
                lanEnabled = false,
                lanAddress = "",
                currentAsset = "",
                progress = 0.0,
                sourceKind = "",
                bytesPerSec = 0,
                apiRequests = 0,
                dnsIntercepted = 0,
            )
        )

        SodNative.nativeInit(filesDir.absolutePath)

        var perApp = true
        try {
            val status = JSONObject(SodNative.nativeGetStatusJson())
            perApp = status.optBoolean("per_app_vpn", true)
        } catch (_: Throwable) {
        }

        val builder = Builder()
            .setSession("Sirius Local VPN")
            .setMtu(1500)
            .setBlocking(false)
            .addAddress("10.8.0.2", 24)
            .addDnsServer("10.8.0.1")
            .addRoute("10.8.0.1", 32)
            .addRoute("198.18.0.0", 16)

        // Prefer Per-App VPN targeting com.kms.worlddaistar if installed; else exclude self
        var perAppOk = false
        try {
            if (perApp) {
                packageManager.getPackageInfo("com.kms.worlddaistar", 0)
                builder.addAllowedApplication("com.kms.worlddaistar")
                perAppOk = true
            }
        } catch (_: Throwable) {
        }
        if (!perAppOk) {
            try {
                builder.addDisallowedApplication(packageName)
            } catch (_: Throwable) {
            }
        }

        tunInterface = builder.establish()
        val pfd = tunInterface
        if (pfd == null) {
            lastError = "VpnService.Builder.establish() 返回空（请确认 VPN 权限已授权且无其他 VPN 冲突）"
            Log.e("SiriusVPN", lastError)
            SodNative.nativeStopVpn()
            stopSelf()
            return START_NOT_STICKY
        }

        val fd = pfd.detachFd()
        val rc = if (fd >= 0) SodNative.nativeStartVpnFd(fd) else -1
        if (rc == 0) {
            lastError = ""
            Log.i("SiriusVPN", "TUN started fd=$fd perAppOk=$perAppOk")
            isRunning = true
            handler.postDelayed(pollRunnable, 1000)
        } else {
            val rustErr = SodNative.nativeLastError().trim()
            lastError = if (rustErr.isNotEmpty()) rustErr else "nativeStartVpnFd failed (rc=$rc, fd=$fd)"
            Log.e("SiriusVPN", lastError)
            SodNative.nativeStopVpn()
            stopSelf()
        }
        return START_STICKY
    }

    private fun stopVpn() {
        isRunning = false
        lastNotifSnapshot = null
        handler.removeCallbacks(pollRunnable)
        SodNative.nativeStopVpn()
        try {
            tunInterface?.close()
        } catch (_: Throwable) {
        }
        tunInterface = null
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        stopVpn()
        super.onDestroy()
    }
}
