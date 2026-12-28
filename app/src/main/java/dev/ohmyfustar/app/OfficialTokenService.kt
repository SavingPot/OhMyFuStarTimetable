package dev.ohmyfustar.app

import android.os.RemoteException
import java.io.BufferedReader
import java.io.InputStreamReader
import java.util.concurrent.TimeUnit

/** Runs in a Shizuku user-service process with shell (log) privileges. */
class OfficialTokenService : ITokenCaptureService.Stub() {
    override fun destroy() {
        exit()
    }

    override fun exit() {
        System.exit(0)
    }

    private fun runShell(vararg command: String) {
        try {
            val p = ProcessBuilder(*command).redirectErrorStream(true).start()
            p.waitFor(6, TimeUnit.SECONDS)
            p.destroy()
        } catch (_: Exception) {
        }
    }

    @Throws(RemoteException::class)
    override fun captureOfficialUrl(timeoutSeconds: Int): String {
        // Bring official FuStar home fresh, then clear logcat and watch for the
        // appId=37 URL. The user only needs to tap "个人课表查询" once.
        runShell("am", "force-stop", "com.systoon.fushida")
        runShell("logcat", "-c")
        runShell(
            "am", "start", "-n",
            "com.systoon.fushida/com.systoon.launcher.business.activity.SplashActivity",
        )
        val process = try {
            ProcessBuilder("logcat", "-v", "time").redirectErrorStream(false).start()
        } catch (_: Exception) {
            runShell("am", "start", "-n", "$SELF_PACKAGE/.MainActivity")
            return ""
        }
        val deadline = System.currentTimeMillis() + timeoutSeconds * 1000L
        val pattern = Regex(
            """https://org\.app\.fjnu\.edu\.cn/workbench/member/app/getOauthCodeNew\?[^\s"'<>]+"""
        )
        var match = ""
        try {
            BufferedReader(InputStreamReader(process.inputStream)).use { reader ->
                while (System.currentTimeMillis() < deadline && match.isEmpty()) {
                    if (reader.ready()) {
                        val line = reader.readLine() ?: break
                        for (m in pattern.findAll(line)) {
                            if (m.value.contains("appId=37")) {
                                match = m.value
                                break
                            }
                        }
                    } else {
                        Thread.sleep(50)
                    }
                }
            }
        } catch (_: Exception) {
        } finally {
            process.destroy()
            // Switch back to our app so validation/result is visible immediately.
            runShell("am", "start", "-n", "$SELF_PACKAGE/.MainActivity")
        }
        return match
    }

    companion object {
        private const val SELF_PACKAGE = "dev.ohmyfustar.app"
    }
}
