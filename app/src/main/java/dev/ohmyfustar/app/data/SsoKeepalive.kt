package dev.ohmyfustar.app.data

import android.content.Context
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequest
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import dev.ohmyfustar.login.CookieHeader
import dev.ohmyfustar.login.Workbench
import java.util.concurrent.TimeUnit

/** Keeps the org.app unified-auth session alive while the timetable is installed. */
object SsoKeepalive {
    private const val WORK_NAME = "timetable-sso-keepalive"

    fun schedule(context: Context) {
        val constraints = Constraints.Builder()
            .setRequiredNetworkType(NetworkType.CONNECTED)
            .build()
        val request = PeriodicWorkRequest.Builder(
            SsoKeepaliveWorker::class.java,
            15,
            TimeUnit.MINUTES,
        ).setConstraints(constraints).build()
        WorkManager.getInstance(context).enqueueUniquePeriodicWork(
            WORK_NAME,
            ExistingPeriodicWorkPolicy.KEEP,
            request,
        )
    }
}

class SsoKeepaliveWorker(
    context: Context,
    params: WorkerParameters,
) : Worker(context, params) {
    override fun doWork(): Result {
        val prefs = AppPrefs.get(applicationContext)
        val current = prefs.getString("oauth_url", "").orEmpty()
        if (current.contains("getOauthCodeNew")) {
            Workbench.probe(current, "xskbcxMobile_cxTimeTableIndex")
            return Result.success()
        }
        val sso = CookieHeader.sanitize(prefs.getString("sso_cookie", "").orEmpty())
        if (sso.isBlank()) return Result.success()
        if (!current.startsWith("cookie:")) return Result.success()
        val renewed = SsoRenewer().renew(sso) ?: return Result.success()
        prefs.edit().putString("oauth_url", "cookie:$renewed").apply()
        return Result.success()
    }
}
