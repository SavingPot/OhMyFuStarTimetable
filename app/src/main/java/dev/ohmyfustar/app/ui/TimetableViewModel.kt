package dev.ohmyfustar.app.ui

import android.app.Application
import android.content.ComponentName
import android.content.ServiceConnection
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.os.IBinder
import android.util.Log
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.ohmyfustar.app.ITokenCaptureService
import dev.ohmyfustar.app.OfficialTokenService
import dev.ohmyfustar.app.data.AppPrefs
import dev.ohmyfustar.app.data.SsoKeepalive
import dev.ohmyfustar.app.data.SsoRenewer
import dev.ohmyfustar.app.data.CookieCodec
import dev.ohmyfustar.app.data.CookiePersistence
import dev.ohmyfustar.app.data.Timetable
import dev.ohmyfustar.app.data.TimetableRepository
import dev.ohmyfustar.app.data.TokenExpiredException
import dev.ohmyfustar.app.data.parseTimetable
import dev.ohmyfustar.app.reminder.NextClassNotifier
import dev.ohmyfustar.app.reminder.ReminderScheduler
import dev.ohmyfustar.app.widget.TimetableWidget
import dev.ohmyfustar.login.LoginSession
import dev.ohmyfustar.login.SessionStore
import dev.ohmyfustar.login.SharedCode
import dev.ohmyfustar.app.SsoPresets
import dev.ohmyfustar.login.Workbench
import androidx.glance.appwidget.updateAll
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import rikka.shizuku.Shizuku
import okhttp3.Cookie

data class UiState(
    val token: String? = null,
    /** Manual semester override; blank means auto-detect. */
    val xnm: String = "",
    val xqm: String = "",
    /** Detected semester label, e.g. "2026-2027 第1学期". */
    val detected: String = "",
    val timetable: Timetable? = null,
    val week: Int = 1,
    /** The real current week; used to hide the "回到本周" action. */
    val currentWeek: Int = 1,
    val reminderEnabled: Boolean = true,
    val reminderFirst: Int = 45,
    val reminderSecond: Int = 23,
    val loading: Boolean = false,
    val error: String? = null,
)

class TimetableViewModel(app: Application) : AndroidViewModel(app) {
    private val prefs = AppPrefs.get(app)
    private val repository = TimetableRepository(
        object : CookiePersistence {
            override fun load(): List<Cookie> =
                CookieCodec.decode(prefs.getString("cookies", null))

            override fun save(cookies: List<Cookie>) {
                prefs.edit().putString("cookies", CookieCodec.encode(cookies)).apply()
            }
        }
    )

    private val sessionStore = SessionStore(prefs, key = "oauth_url")

    private val _state = MutableStateFlow(
        UiState(
            token = sessionStore.loadPayload(),
            xnm = prefs.getString("sem_xnm", "") ?: "",
            xqm = prefs.getString("sem_xqm", "") ?: "",
            detected = prefs.getString("cache_detected", "") ?: "",
            timetable = prefs.getString("cache_json", null)?.let {
                runCatching { parseTimetable(it) }.getOrNull()
            },
            week = prefs.getInt("cache_week", prefs.getInt("last_week", 1)),
            currentWeek = prefs.getInt(
                "cache_current_week",
                prefs.getInt("last_week", 1),
            ),
            reminderEnabled = prefs.getBoolean(ReminderScheduler.KEY_ENABLED, true),
            reminderFirst = prefs.getInt(ReminderScheduler.KEY_FIRST, 45),
            reminderSecond = prefs.getInt(ReminderScheduler.KEY_SECOND, 23),
        )
    )
    val state = _state.asStateFlow()

    private var job: Job? = null
    private var renewing = false
    private var captureConnection: ServiceConnection? = null

    private val captureArgs by lazy {
        val app = getApplication<Application>()
        val pkg = app.packageManager.getPackageInfo(app.packageName, 0)
        Shizuku.UserServiceArgs(
            ComponentName(app, OfficialTokenService::class.java.name),
        )
            .daemon(false)
            .processNameSuffix("capture")
            .debuggable((app.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0)
            .version(pkg.versionCode)
    }

    private val shizukuPermissionListener: Shizuku.OnRequestPermissionResultListener =
        object : Shizuku.OnRequestPermissionResultListener {
            override fun onRequestPermissionResult(requestCode: Int, grantResult: Int) {
                if (requestCode != REQ_SHIZUKU_CAPTURE) return
                runCatching {
                    Shizuku.removeRequestPermissionResultListener(shizukuPermissionListener)
                }
                if (grantResult == PackageManager.PERMISSION_GRANTED) {
                    startOfficialCapture()
                } else {
                    _state.update {
                        it.copy(
                            loading = false,
                            error = "Shizuku 权限被拒绝，无法一键抓取官方 token",
                        )
                    }
                }
            }
        }

    /** Phone-only capture: use Shizuku shell UID to read official App logcat. */
    fun captureOfficialToken() {
        if (!runCatching { Shizuku.pingBinder() }.getOrDefault(false)) {
            _state.update {
                it.copy(error = "一键抓取需要 Shizuku 正在运行（请先启动 Shizuku）")
            }
            return
        }
        if (Shizuku.isPreV11()) {
            _state.update { it.copy(error = "Shizuku 版本过低，无法一键抓取官方 token") }
            return
        }
        val granted = runCatching { Shizuku.checkSelfPermission() }.getOrDefault(-1)
        if (granted == PackageManager.PERMISSION_GRANTED) {
            startOfficialCapture()
            return
        }
        if (Shizuku.shouldShowRequestPermissionRationale()) {
            _state.update {
                it.copy(error = "Shizuku 权限已被拒绝，请先在 Shizuku 里重新授权本应用")
            }
            return
        }
        runCatching { Shizuku.addRequestPermissionResultListener(shizukuPermissionListener) }
        runCatching { Shizuku.requestPermission(REQ_SHIZUKU_CAPTURE) }
            .onFailure { failure ->
                _state.update { state ->
                    state.copy(
                        error = "请求 Shizuku 权限失败：${failure.message ?: failure.javaClass.simpleName}",
                    )
                }
            }
    }

    private fun startOfficialCapture() {
        job?.cancel()
        _state.update {
            it.copy(
                loading = true,
                error = "正在自动打开官方福Star并抓取，请勿操作手机（最多 90 秒）；如果没有自动操作，请手动打开福Star →「个人课表查询」",
            )
        }
        job = viewModelScope.launch {
            try {
                val service = withTimeout(15_000L) { bindCaptureService() }
                val captured = try {
                    withContext(Dispatchers.IO) { service.captureOfficialUrl(90) }
                } finally {
                    unbindCaptureService()
                }
                Log.d("OhMyFuStar", "official capture len=${captured.length}")
                if (captured.isBlank()) {
                    _state.update {
                        it.copy(
                            loading = false,
                            error = "未抓取到官方 token：请确认 Shizuku 在运行；如果没有自动操作，请在 90 秒内手动打开官方福Star →「个人课表查询」",
                        )
                    }
                    return@launch
                }
                val parsed = Workbench.parse(captured)
                if (parsed == null) {
                    _state.update {
                        it.copy(loading = false, error = "抓取到的官方 URL 格式无法解析")
                    }
                    return@launch
                }
                val target = Workbench.url(
                    parsed.token,
                    parsed.sno,
                    SsoPresets.Timetable.appId,
                    SsoPresets.Timetable.redirectUri,
                    parsed.userId,
                )
                val ok = withContext(Dispatchers.IO) {
                    Workbench.probe(target, "xskbcxMobile_cxTimeTableIndex")
                }
                if (!ok) {
                    _state.update {
                        it.copy(
                            loading = false,
                            error = "已抓取到官方 token，但验证工作台 URL 失败，请重试",
                        )
                    }
                    return@launch
                }
                prefs.edit().remove("sso_cookie").apply()
                sessionStore.save(LoginSession.OAuthUrl(target))
                prefs.edit().remove("cookies").apply()
                _state.update { it.copy(token = target, error = null, loading = false) }
                Log.d("OhMyFuStar", "official capture saved")
                refresh()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                _state.update {
                    it.copy(
                        loading = false,
                        error = "一键抓取失败：${e.message ?: e.javaClass.simpleName}",
                    )
                }
            }
        }
    }

    private suspend fun bindCaptureService(): ITokenCaptureService =
        suspendCancellableCoroutine { cont ->
            val connection = object : ServiceConnection {
                override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
                    if (service != null && service.pingBinder()) {
                        val api = ITokenCaptureService.Stub.asInterface(service)
                        if (cont.isActive) cont.resume(api)
                    } else if (cont.isActive) {
                        cont.resumeWithException(IllegalStateException("无效的 Shizuku 服务"))
                    }
                }

                override fun onServiceDisconnected(name: ComponentName?) {}
            }
            captureConnection = connection
            try {
                Shizuku.bindUserService(captureArgs, connection)
            } catch (e: Throwable) {
                if (cont.isActive) cont.resumeWithException(e)
            }
            cont.invokeOnCancellation { unbindCaptureService() }
        }

    private fun unbindCaptureService() {
        val connection = captureConnection ?: return
        captureConnection = null
        runCatching { Shizuku.unbindUserService(captureArgs, connection, true) }
    }

    override fun onCleared() {
        unbindCaptureService()
        runCatching { Shizuku.removeRequestPermissionResultListener(shizukuPermissionListener) }
        super.onCleared()
    }

    init {
        SsoKeepalive.schedule(getApplication())
        val token = _state.value.token
        val fresh = System.currentTimeMillis() - prefs.getLong("cache_time", 0L) < 10 * 60_000L
        NextClassNotifier.clearHidden(getApplication())
        if (token != null && !fresh) refresh()
        refreshExtras()
        ReminderScheduler.reschedule(getApplication(), catchUp = true)
    }

    /** Keeps the "next class" notification and home-screen widget in sync. */
    private fun refreshExtras() {
        val app = getApplication<Application>()
        NextClassNotifier.update(app)
        viewModelScope.launch {
            runCatching { TimetableWidget().updateAll(app) }
        }
    }

    fun saveReminderSettings(enabled: Boolean, first: Int, second: Int) {
        val a = first.coerceIn(1, 180)
        val b = second.coerceIn(1, 180)
        prefs.edit()
            .putBoolean(ReminderScheduler.KEY_ENABLED, enabled)
            .putInt(ReminderScheduler.KEY_FIRST, a)
            .putInt(ReminderScheduler.KEY_SECOND, b)
            .apply()
        _state.update {
            it.copy(
                reminderEnabled = enabled,
                reminderFirst = a,
                reminderSecond = b,
            )
        }
        if (enabled) ReminderScheduler.ensureChannel(getApplication())
        ReminderScheduler.reschedule(getApplication(), catchUp = true)
    }

    fun importToken(url: String) {
        val session = SharedCode.parse(url)
        if (session == null || session is LoginSession.SsoCookie ||
            session is LoginSession.BearerToken
        ) {
            _state.update {
                it.copy(error = "需要课表工作台共享码，或 cookie:/jsessionid: 共享会话")
            }
            return
        }
        if (session is LoginSession.OAuthUrl) {
            val parsed = Workbench.parse(session.url)
            Log.d("OhMyFuStar", "importToken url_len=${session.url.length} workbench=${parsed != null}")
            if (parsed != null) {
                val target = Workbench.url(
                    parsed.token,
                    parsed.sno,
                    SsoPresets.Timetable.appId,
                    SsoPresets.Timetable.redirectUri,
                    parsed.userId,
                )
                job?.cancel()
                _state.update { it.copy(loading = true, error = "正在用共享码换取课表 token…") }
                job = viewModelScope.launch {
                    val ok = withContext(Dispatchers.IO) {
                        Workbench.probe(target, "xskbcxMobile_cxTimeTableIndex")
                    }
                    if (!ok) {
                        _state.update {
                            it.copy(loading = false, error = "共享码登录失败：工作台 token 无效或换取失败")
                        }
                        return@launch
                    }
                    prefs.edit().remove("sso_cookie").apply()
                    sessionStore.save(LoginSession.OAuthUrl(target))
                    prefs.edit().remove("cookies").apply()
                    _state.update { it.copy(token = target, error = null, loading = false) }
                    refresh()
                }
                return
            }
        }
        // The shared code may belong to another account; a stored SSO session
        // from a previous login would silently renew the wrong user.
        prefs.edit().remove("sso_cookie").apply()
        storeSession(session)
    }

    /**
     * Session obtained from the official SSO WebView. A scan must yield the
     * open-platform tokenKey; it is exchanged for a workbench URL and verified
     * before anything is saved, so failures are explicit instead of silently
     * keeping a short-lived cookie.
     */
    fun importSession(
        cookie: String,
        ssoCookie: String? = null,
        workbenchToken: String? = null,
        workbenchSno: String? = null,
    ) {
        val token = workbenchToken?.trim().orEmpty()
        val sno = workbenchSno?.trim().orEmpty()
        if (token.isEmpty() || sno.isEmpty()) {
            _state.update {
                it.copy(error = "SSO 登录失败：未获取到工作台 token，请重新扫码")
            }
            return
        }
        val url = Workbench.url(
            token,
            sno,
            SsoPresets.Timetable.appId,
            SsoPresets.Timetable.redirectUri,
        )
        job?.cancel()
        _state.update { it.copy(loading = true, error = "正在换取工作台 token…") }
        job = viewModelScope.launch {
            val ok = withContext(Dispatchers.IO) {
                Workbench.probe(url, "xskbcxMobile_cxTimeTableIndex")
            }
            if (!ok) {
                _state.update {
                    it.copy(
                        loading = false,
                        error = "SSO 登录失败：换取工作台 token 失败，请重新扫码",
                    )
                }
                return@launch
            }
            if (!ssoCookie.isNullOrBlank()) {
                prefs.edit().putString("sso_cookie", ssoCookie).apply()
            } else {
                prefs.edit().remove("sso_cookie").apply()
            }
            sessionStore.save(LoginSession.OAuthUrl(url))
            prefs.edit().remove("cookies").apply()
            _state.update { it.copy(token = url, error = null, loading = false) }
            refresh()
        }
    }

    private fun storeSession(session: LoginSession) {
        sessionStore.save(session)
        prefs.edit().remove("cookies").apply()
        _state.update { it.copy(token = session.payload, error = null) }
        refresh()
    }

    /** Blank values switch the app back to auto-detection. */
    fun setSemester(xnm: String, xqm: String) {
        val x = xnm.trim()
        val q = xqm.trim()
        prefs.edit().putString("sem_xnm", x).putString("sem_xqm", q).apply()
        _state.update { it.copy(xnm = x, xqm = q) }
        refresh()
    }

    fun clearToken() {
        sessionStore.clear()
        val weekKeys = prefs.all.keys.filter { it.startsWith("cache_week_json_") }
        val edit = prefs.edit()
            .remove("cookies")
            .remove("cache_json")
            .remove("cache_xnm")
            .remove("cache_xqm")
            .remove("cache_week1")
            .remove("cache_detected")
            .remove("cache_time")
            .remove("sso_cookie")
        weekKeys.forEach { edit.remove(it) }
        edit.apply()
        _state.update {
            it.copy(token = null, timetable = null, detected = "", error = null)
        }
        refreshExtras()
        ReminderScheduler.reschedule(getApplication(), catchUp = false)
    }

    private fun weekCacheKey(xnm: String, xqm: String, week: Int): String =
        "cache_week_json_${xnm.trim()}_${xqm.trim()}_$week"

    private fun cachedWeek(week: Int): Timetable? {
        val s = _state.value
        val xnm = s.xnm.trim().ifEmpty { prefs.getString("cache_xnm", "").orEmpty() }
        val xqm = s.xqm.trim().ifEmpty { prefs.getString("cache_xqm", "").orEmpty() }
        if (xnm.isBlank() || xqm.isBlank()) return null
        val raw = prefs.getString(weekCacheKey(xnm, xqm, week), null) ?: return null
        return runCatching { parseTimetable(raw) }.getOrNull()
    }

    private fun showCachedWeek(week: Int, message: String): Boolean {
        val cached = cachedWeek(week) ?: return false
        _state.update {
            it.copy(
                timetable = cached,
                week = week,
                loading = false,
                error = message,
            )
        }
        return true
    }

    fun refresh() {
        val s = _state.value
        val token = s.token ?: return
        load(token, s.xnm, s.xqm, null)
    }

    fun loadWeek(week: Int) {
        val s = _state.value
        val token = s.token ?: return
        if (week !in 1..30) return
        load(token, s.xnm, s.xqm, week)
    }

    private fun load(token: String, xnm: String, xqm: String, forcedWeek: Int?) {
        job?.cancel()
        job = viewModelScope.launch {
            _state.update { it.copy(loading = true, error = null) }
            try {
                val result = withContext(Dispatchers.IO) {
                    repository.load(
                        oauthUrl = token,
                        xnmOverride = xnm,
                        xqmOverride = xqm,
                        forcedWeek = forcedWeek,
                        cachedXnm = prefs.getString("cache_xnm", "") ?: "",
                        cachedXqm = prefs.getString("cache_xqm", "") ?: "",
                        cachedWeek1 = prefs.getString("cache_week1", "") ?: "",
                    )
                }
                val label = listOfNotNull(
                    result.timetable.year.takeIf { it.isNotBlank() },
                    result.timetable.term.takeIf { it.isNotBlank() }?.let { "第${it}学期" },
                ).joinToString(" ")
                val newCurrentWeek =
                    if (forcedWeek == null) result.week else _state.value.currentWeek
                prefs.edit()
                    .putString("cache_xnm", result.semester.xnm)
                    .putString("cache_xqm", result.semester.xqm)
                    .putString("cache_week1", result.week1)
                    .putString("cache_json", result.raw)
                    .putString(
                        weekCacheKey(result.semester.xnm, result.semester.xqm, result.week),
                        result.raw,
                    )
                    .putString("cache_detected", label)
                    .putInt("cache_week", result.week)
                    .putInt("cache_current_week", newCurrentWeek)
                    .putInt("last_week", result.week)
                    .putLong("cache_time", System.currentTimeMillis())
                    .apply()
                _state.update {
                    it.copy(
                        timetable = result.timetable,
                        week = result.week,
                        currentWeek = newCurrentWeek,
                        loading = false,
                        detected = label,
                    )
                }
                ReminderScheduler.reschedule(getApplication(), catchUp = true)
                refreshExtras()
                if (forcedWeek == null && result.week < 30) {
                    val nextWeek = result.week + 1
                    try {
                        val next = withContext(Dispatchers.IO) {
                            repository.load(
                                oauthUrl = token,
                                xnmOverride = xnm,
                                xqmOverride = xqm,
                                forcedWeek = nextWeek,
                                cachedXnm = result.semester.xnm,
                                cachedXqm = result.semester.xqm,
                                cachedWeek1 = result.week1,
                            )
                        }
                        prefs.edit()
                            .putString(
                                weekCacheKey(next.semester.xnm, next.semester.xqm, next.week),
                                next.raw,
                            )
                            .apply()
                    } catch (e: CancellationException) {
                        throw e
                    } catch (_: Exception) {
                        // Next-week prefetch is best effort; cached weeks remain usable.
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: TokenExpiredException) {
                val ssoCookie = prefs.getString("sso_cookie", null)
                if (!ssoCookie.isNullOrBlank() && !renewing) {
                    renewing = true
                    _state.update {
                        it.copy(loading = true, error = "登录已过期，正在自动续期…")
                    }
                    viewModelScope.launch {
                        val renewed = withContext(Dispatchers.IO) {
                            SsoRenewer().renew(ssoCookie)
                        }
                        renewing = false
                        if (renewed != null) {
                            val value = "cookie:$renewed"
                            prefs.edit().putString("oauth_url", value).apply()
                            _state.update { it.copy(token = value, error = null) }
                            refresh()
                        } else {
                            val fallbackWeek = forcedWeek ?: _state.value.currentWeek
                            if (!showCachedWeek(
                                    fallbackWeek,
                                    "登录已过期，已显示第 $fallbackWeek 周缓存课表，请重新扫码更新",
                                )
                            ) {
                                _state.update {
                                    it.copy(loading = false, error = "登录已过期，请重新扫码")
                                }
                            }
                        }
                    }
                } else {
                    val fallbackWeek = forcedWeek ?: _state.value.currentWeek
                    if (showCachedWeek(
                            fallbackWeek,
                            "token 已失效，已显示第 $fallbackWeek 周缓存课表，请重新扫码更新" +
                                (e.message?.let { m -> " [$m]" } ?: ""),
                        )
                    ) {
                        // Cached week shown; keep the token so the user can retry later.
                    } else {
                        _state.update {
                            it.copy(
                                loading = false,
                                error = "token 已失效，请重新扫码导入" +
                                    (e.message?.let { m -> " [$m]" } ?: ""),
                            )
                        }
                    }
                }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                Log.d("OhMyFuStar", "load failed: ${e.javaClass.simpleName}: ${e.message}")
                val fallbackWeek = forcedWeek ?: _state.value.currentWeek
                if (showCachedWeek(
                        fallbackWeek,
                        "网络不可用，已显示第 $fallbackWeek 周缓存课表",
                    )
                ) {
                    // Cached week shown; token may still be valid on campus network.
                } else {
                    _state.update {
                        it.copy(
                            loading = false,
                            error = e.message ?: "加载失败，请检查校园网或 token",
                        )
                    }
                }
            }
        }
    }
    companion object {
        private const val REQ_SHIZUKU_CAPTURE = 42071
    }

}