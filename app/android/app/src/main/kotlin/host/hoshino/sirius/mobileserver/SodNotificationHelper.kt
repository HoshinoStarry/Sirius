package host.hoshino.sirius.mobileserver

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.drawable.Icon
import android.os.Build
import android.view.View
import android.widget.RemoteViews

object SodNotificationHelper {
    const val CHANNEL_ID = "sod_vpn_live_updates"
    const val NOTIF_ID = 1001

    fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val mgr = context.getSystemService(NotificationManager::class.java)
            val channel = NotificationChannel(
                CHANNEL_ID,
                "Sirius",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                setShowBadge(false)
            }
            mgr.createNotificationChannel(channel)
        }
    }

    fun buildNotification(
        context: Context,
        vpnRunning: Boolean,
        lanEnabled: Boolean,
        lanAddress: String,
        currentAsset: String,
        progress: Double,
        sourceKind: String,
        bytesPerSec: Long,
        apiRequests: Long,
        dnsIntercepted: Long,
    ): Notification {
        ensureChannel(context)
        val mgr = context.getSystemService(NotificationManager::class.java)

        val openIntent = PendingIntent.getActivity(
            context,
            0,
            Intent(context, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val stopIntent = PendingIntent.getService(
            context,
            1,
            Intent(context, SodVpnService::class.java).apply { action = SodVpnService.ACTION_STOP },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val pct = (progress * 100.0).toInt().coerceIn(0, 100)
        val speedText = when {
            bytesPerSec < 1024L -> "$bytesPerSec B/s"
            bytesPerSec < 1024L * 1024L -> String.format("%.1f KB/s", bytesPerSec / 1024.0)
            else -> String.format("%.2f MB/s", bytesPerSec / 1024.0 / 1024.0)
        }
        val shortAsset = currentAsset.substringAfterLast('/').ifEmpty { currentAsset }
        val streaming = shortAsset.isNotEmpty()

        val title = when {
            streaming -> shortAsset
            vpnRunning && lanEnabled -> "VPN · $lanAddress"
            vpnRunning -> "VPN 运行中"
            lanEnabled -> "LAN · $lanAddress"
            else -> "Sirius"
        }

        val detail = if (streaming) {
            "$pct% · $speedText"
        } else {
            "API $apiRequests · DNS $dnsIntercepted"
        }

        val criticalChip = when {
            streaming -> "$pct%"
            vpnRunning && lanEnabled -> "LAN"
            vpnRunning -> "VPN"
            lanEnabled -> "LAN"
            else -> "Sirius"
        }

        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(context, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(context)
        }

        val largeIcon = try {
            BitmapFactory.decodeResource(context.resources, R.mipmap.ic_launcher)
        } catch (_: Throwable) {
            null
        }

        builder
            .setSmallIcon(R.drawable.ic_stat_sirius)
            .setContentTitle(title)
            .setContentText(detail)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(openIntent)
            .setColor(Color.parseColor("#4F46E5"))
            .addAction(
                Notification.Action.Builder(
                    null,
                    "停止",
                    stopIntent
                ).build()
            )
        if (largeIcon != null) {
            builder.setLargeIcon(largeIcon)
        }

        var canPromote = false
        if (Build.VERSION.SDK_INT >= 36) {
            canPromote = try {
                (mgr.javaClass.getMethod("canPostPromotedNotifications").invoke(mgr) as? Boolean) ?: false
            } catch (_: Throwable) {
                false
            }
        }

        if (canPromote) {
            // Android 16+ Live Updates (PROMOTED_ONGOING): custom views disable promotion,
            // so customize via ic_stat_sirius, largeIcon, shortCriticalText & ProgressStyle segments/tracker.
            try {
                builder.javaClass.getMethod("setRequestPromotedOngoing", Boolean::class.javaPrimitiveType)
                    .invoke(builder, true)
                builder.javaClass.getMethod("setShortCriticalText", CharSequence::class.java)
                    .invoke(builder, criticalChip)
                if (streaming) {
                    applyProgressStyle(context, builder, pct)
                }
            } catch (_: Throwable) {
            }
        } else {
            val compactView = RemoteViews(context.packageName, R.layout.notification_sirius).apply {
                setTextViewText(R.id.sod_notif_title, title)
                setTextViewText(R.id.sod_notif_badge, criticalChip)
                setTextViewText(R.id.sod_notif_detail, detail)
                if (streaming) {
                    setViewVisibility(R.id.sod_notif_progress, View.VISIBLE)
                    setProgressBar(R.id.sod_notif_progress, 100, pct, false)
                } else {
                    setViewVisibility(R.id.sod_notif_progress, View.GONE)
                }
            }
            builder
                .setCustomContentView(compactView)
                .setCustomBigContentView(compactView)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                builder.setStyle(Notification.DecoratedCustomViewStyle())
            }
            if (streaming) {
                builder.setProgress(100, pct, false)
            }
        }

        return builder.build()
    }

    private fun applyProgressStyle(context: Context, builder: Notification.Builder, pct: Int) {
        val psClass = Class.forName("android.app.Notification\$ProgressStyle")
        val ps = psClass.getDeclaredConstructor().newInstance()
        psClass.getMethod("setProgress", Int::class.javaPrimitiveType).invoke(ps, pct)
        try {
            psClass.getMethod("setStyledByProgress", Boolean::class.javaPrimitiveType).invoke(ps, true)
            val trackerIcon = Icon.createWithResource(context, R.drawable.ic_stat_sirius)
            psClass.getMethod("setProgressTrackerIcon", Icon::class.java).invoke(ps, trackerIcon)

            val segClass = Class.forName("android.app.Notification\$ProgressStyle\$Segment")
            val seg = segClass.getConstructor(Int::class.javaPrimitiveType).newInstance(100)
            segClass.getMethod("setColor", Int::class.javaPrimitiveType)
                .invoke(seg, Color.parseColor("#4F46E5"))
            psClass.getMethod("addProgressSegment", segClass).invoke(ps, seg)
        } catch (_: Throwable) {
        }
        builder.javaClass.getMethod("setStyle", Notification.Style::class.java).invoke(builder, ps)
    }

    fun update(
        context: Context,
        vpnRunning: Boolean,
        lanEnabled: Boolean,
        lanAddress: String,
        currentAsset: String,
        progress: Double,
        sourceKind: String,
        bytesPerSec: Long,
        apiRequests: Long,
        dnsIntercepted: Long,
    ) {
        val mgr = context.getSystemService(NotificationManager::class.java)
        val notif = buildNotification(
            context,
            vpnRunning,
            lanEnabled,
            lanAddress,
            currentAsset,
            progress,
            sourceKind,
            bytesPerSec,
            apiRequests,
            dnsIntercepted,
        )
        mgr.notify(NOTIF_ID, notif)
    }
}
