package host.hoshino.sirius.mobileserver

import android.Manifest
import android.app.Activity
import android.app.NotificationManager
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.net.VpnService
import android.os.Build
import android.provider.OpenableColumns
import android.provider.Settings
import androidx.core.content.FileProvider
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File

class MainActivity : FlutterActivity() {
    companion object {
        private const val VPN_REQ_CODE = 2001
        private const val VPN_AUTH_ONLY_REQ_CODE = 2002
        private const val NOTIF_REQ_CODE = 2003
        private const val PICK_FILE_REQ_CODE = 2004
        private const val CHANNEL = "host.hoshino.sirius.mobileserver/vpn"
    }

    private var pendingVpnResult: MethodChannel.Result? = null
    private var pendingNotifResult: MethodChannel.Result? = null
    private var pendingPickFileResult: MethodChannel.Result? = null
    private var startVpnAfterNotif = false

    private fun isNotificationPermissionGranted(): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        } else {
            true
        }
    }

    private fun isLiveUpdatesPermissionGranted(): Boolean {
        if (Build.VERSION.SDK_INT < 36) return true
        return try {
            val nm = getSystemService(NotificationManager::class.java)
            val m = NotificationManager::class.java.getMethod("canPostPromotedNotifications")
            (m.invoke(nm) as? Boolean) ?: true
        } catch (_: Throwable) {
            true
        }
    }

    private fun openLiveUpdatesSettings() {
        try {
            startActivity(
                Intent("android.settings.APP_NOTIFICATION_PROMOTION_SETTINGS").apply {
                    putExtra(Settings.EXTRA_APP_PACKAGE, packageName)
                }
            )
        } catch (_: Throwable) {
            try {
                startActivity(
                    Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).apply {
                        putExtra(Settings.EXTRA_APP_PACKAGE, packageName)
                    }
                )
            } catch (_: Throwable) {
            }
        }
    }

    private fun proceedWithVpnStart() {
        val prep = VpnService.prepare(this)
        if (prep != null) {
            startActivityForResult(prep, VPN_REQ_CODE)
        } else {
            launchVpnService()
            pendingVpnResult?.success(true)
            pendingVpnResult = null
        }
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        SodNative.nativeInit(filesDir.absolutePath)

        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "getPermissionStatus" -> {
                        result.success(
                            mapOf(
                                "vpn" to (VpnService.prepare(this) == null),
                                "notifications" to isNotificationPermissionGranted(),
                                "live_updates" to isLiveUpdatesPermissionGranted(),
                                "sdk_int" to Build.VERSION.SDK_INT,
                            )
                        )
                    }
                    "requestNotificationsPermission" -> {
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !isNotificationPermissionGranted()) {
                            pendingNotifResult = result
                            startVpnAfterNotif = false
                            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTIF_REQ_CODE)
                        } else {
                            result.success(true)
                        }
                    }
                    "requestVpnPermission" -> {
                        val prep = VpnService.prepare(this)
                        if (prep != null) {
                            pendingVpnResult = result
                            startActivityForResult(prep, VPN_AUTH_ONLY_REQ_CODE)
                        } else {
                            result.success(true)
                        }
                    }
                    "openLiveUpdatesSettings" -> {
                        openLiveUpdatesSettings()
                        result.success(true)
                    }
                    "getLastVpnError" -> {
                        result.success(SodVpnService.lastError.ifEmpty { SodNative.nativeLastError() })
                    }
                    "startVpn" -> {
                        pendingVpnResult = result
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !isNotificationPermissionGranted()) {
                            startVpnAfterNotif = true
                            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTIF_REQ_CODE)
                        } else {
                            proceedWithVpnStart()
                        }
                    }
                    "stopVpn" -> {
                        startService(
                            Intent(this, SodVpnService::class.java).apply {
                                action = SodVpnService.ACTION_STOP
                            }
                        )
                        result.success(true)
                    }
                    "isVpnRunning" -> result.success(SodVpnService.isRunning)
                    "startServer" -> {
                        val rc = SodNative.nativeStartServer()
                        result.success(rc == 0)
                    }
                    "stopServer" -> {
                        SodNative.nativeStopServer()
                        result.success(true)
                    }
                    "getStatusJson" -> {
                        result.success(SodNative.nativeGetStatusJson())
                    }
                    "updateLiveNotification" -> {
                        val args = call.arguments as? Map<*, *>
                        if (args != null) {
                            SodNotificationHelper.update(
                                applicationContext,
                                vpnRunning = args["vpnRunning"] as? Boolean ?: false,
                                lanEnabled = args["lanEnabled"] as? Boolean ?: false,
                                lanAddress = args["lanAddress"] as? String ?: "",
                                currentAsset = args["currentAsset"] as? String ?: "",
                                progress = (args["progress"] as? Number)?.toDouble() ?: 0.0,
                                sourceKind = args["sourceKind"] as? String ?: "",
                                bytesPerSec = (args["bytesPerSec"] as? Number)?.toLong() ?: 0L,
                                apiRequests = (args["apiRequests"] as? Number)?.toLong() ?: 0L,
                                dnsIntercepted = (args["dnsIntercepted"] as? Number)?.toLong() ?: 0L,
                            )
                        }
                        result.success(true)
                    }
                    "pickFile" -> {
                        if (pendingPickFileResult != null) {
                            result.success(null)
                            return@setMethodCallHandler
                        }
                        pendingPickFileResult = result
                        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                            addCategory(Intent.CATEGORY_OPENABLE)
                            type = "*/*"
                        }
                        try {
                            startActivityForResult(intent, PICK_FILE_REQ_CODE)
                        } catch (e: Exception) {
                            pendingPickFileResult = null
                            result.error("PICK_ERROR", e.message, null)
                        }
                    }
                    "shareFile" -> {
                        val path = call.argument<String>("path")
                        val mimeType = call.argument<String>("mimeType") ?: "application/octet-stream"
                        if (path.isNullOrEmpty()) {
                            result.success(false)
                        } else {
                            try {
                                val file = File(path)
                                if (!file.exists()) {
                                    result.success(false)
                                } else {
                                    val uri = FileProvider.getUriForFile(
                                        this,
                                        "$packageName.fileprovider",
                                        file
                                    )
                                    val sendIntent = Intent(Intent.ACTION_SEND).apply {
                                        type = mimeType
                                        putExtra(Intent.EXTRA_STREAM, uri)
                                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                                    }
                                    val chooser = Intent.createChooser(sendIntent, file.name)
                                    chooser.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                                    startActivity(chooser)
                                    result.success(true)
                                }
                            } catch (e: Exception) {
                                result.error("SHARE_ERROR", e.message, null)
                            }
                        }
                    }
                    else -> result.notImplemented()
                }
            }
    }

    private fun launchVpnService() {
        val intent = Intent(this, SodVpnService::class.java).apply {
            action = SodVpnService.ACTION_START
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            startForegroundService(intent)
        } else {
            startService(intent)
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == NOTIF_REQ_CODE) {
            val granted = grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
            if (startVpnAfterNotif) {
                startVpnAfterNotif = false
                proceedWithVpnStart()
            } else {
                pendingNotifResult?.success(granted)
                pendingNotifResult = null
            }
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == VPN_REQ_CODE) {
            if (resultCode == Activity.RESULT_OK) {
                launchVpnService()
                pendingVpnResult?.success(true)
            } else {
                pendingVpnResult?.success(false)
            }
            pendingVpnResult = null
        } else if (requestCode == VPN_AUTH_ONLY_REQ_CODE) {
            pendingVpnResult?.success(resultCode == Activity.RESULT_OK || VpnService.prepare(this) == null)
            pendingVpnResult = null
        } else if (requestCode == PICK_FILE_REQ_CODE) {
            val cb = pendingPickFileResult
            pendingPickFileResult = null
            val uri = if (resultCode == Activity.RESULT_OK) data?.data else null
            if (uri == null) {
                cb?.success(null)
                return
            }
            try {
                val info = copyPickedUriToCache(uri)
                cb?.success(info)
            } catch (e: Exception) {
                cb?.error("PICK_READ_ERROR", e.message, null)
            }
        }
    }

    private fun copyPickedUriToCache(uri: Uri): Map<String, Any> {
        var displayName = "picked_file"
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) {
                val idx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (idx >= 0) {
                    val raw = c.getString(idx)
                    if (!raw.isNullOrBlank()) displayName = raw
                }
            }
        }
        val safeName = displayName.replace(Regex("[^A-Za-z0-9._-]"), "_")
        val outFile = File(cacheDir, "picked_${System.currentTimeMillis()}_$safeName")
        contentResolver.openInputStream(uri)?.use { input ->
            outFile.outputStream().use { output ->
                input.copyTo(output)
            }
        } ?: throw IllegalStateException("无法读取所选文件")
        return mapOf(
            "name" to displayName,
            "path" to outFile.absolutePath,
            "size" to outFile.length(),
        )
    }
}
