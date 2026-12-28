package dev.ohmyfustar.app.data

import android.util.Log
import dev.ohmyfustar.login.CookieHeader
import java.io.IOException
import java.time.LocalDate
import java.time.temporal.ChronoUnit
import java.util.concurrent.TimeUnit
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.FormBody
import okhttp3.HttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject

const val TIMETABLE_ENDPOINT =
    "https://jwglxt.fjnu.edu.cn/jwglxt/kbcx/xskbcxMobile_cxXsgrkb.html"

private const val TIMETABLE_PAGE =
    "https://jwglxt.fjnu.edu.cn/jwglxt/kbcx/xskbcxMobile_cxTimeTableIndex.html"

private const val UA =
    "Mozilla/5.0 (Linux; Android 14; wv) AppleWebKit/537.36 (KHTML, like Gecko) " +
        "Version/4.0 Chrome/150.0.7871.181 Mobile Safari/537.36"

private const val TAG = "OhMyFuStar"

class TokenExpiredException(message: String = "token expired") : IOException(message)

data class Semester(val xnm: String, val xqm: String)

data class LoadResult(
    val timetable: Timetable,
    val semester: Semester,
    val week: Int,
    /** Monday of week 1, ISO date; cached to skip re-detection later. */
    val week1: String,
    /** Raw JSON of the final query, cached for instant startup. */
    val raw: String,
)

private data class QueryResult(val timetable: Timetable, val raw: String)

class TimetableRepository(private val persistence: CookiePersistence? = null) {
    private val cookieStore = mutableListOf<Cookie>()
    private val lock = Any()

    init {
        persistence?.load()?.let { cookieStore.addAll(it) }
    }

    private val cookieJar = object : CookieJar {
        override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
            synchronized(lock) {
                for (cookie in cookies) {
                    cookieStore.removeAll {
                        it.name == cookie.name &&
                            it.domain == cookie.domain &&
                            it.path == cookie.path
                    }
                    cookieStore.add(cookie)
                }
                persistence?.save(cookieStore.toList())
            }
        }

        override fun loadForRequest(url: HttpUrl): List<Cookie> = synchronized(lock) {
            val now = System.currentTimeMillis()
            cookieStore.removeAll { it.expiresAt < now }
            cookieStore.filter { it.matches(url) }
        }
    }

    private val client = OkHttpClient.Builder()
        .cookieJar(cookieJar)
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(20, TimeUnit.SECONDS)
        .build()

    /**
     * Loads a week.
     *
     * Fast path: cached semester still covers today and the session cookie is
     * alive -> a single POST, ~0.4s instead of the 3s OAuth redirect chain.
     * Empty [xnmOverride]/[xqmOverride] mean auto-detect.
     */
    fun load(
        oauthUrl: String,
        xnmOverride: String,
        xqmOverride: String,
        forcedWeek: Int?,
        cachedXnm: String,
        cachedXqm: String,
        cachedWeek1: String,
    ): LoadResult {
        return try {
            loadOnce(
                oauthUrl, xnmOverride, xqmOverride, forcedWeek,
                cachedXnm, cachedXqm, cachedWeek1,
            )
        } catch (e: TokenExpiredException) {
            // The token may just have failed transiently (expired cookie, flaky
            // redirect). Rebuild the session from scratch and try once more
            // before telling the user to re-import the token.
            Log.d(TAG, "token unusable (${e.message}), retrying from scratch")
            synchronized(lock) { cookieStore.clear() }
            persistence?.save(emptyList())
            loadOnce(
                oauthUrl, xnmOverride, xqmOverride, forcedWeek,
                cachedXnm, cachedXqm, cachedWeek1,
            )
        }
    }

    private fun loadOnce(
        oauthUrl: String,
        xnmOverride: String,
        xqmOverride: String,
        forcedWeek: Int?,
        cachedXnm: String,
        cachedXqm: String,
        cachedWeek1: String,
    ): LoadResult {
        val today = LocalDate.now()
        val override = if (xnmOverride.isNotBlank() && xqmOverride.isNotBlank()) {
            Semester(xnmOverride.trim(), xqmOverride.trim())
        } else {
            null
        }

        val cached = parseCached(cachedXnm, cachedXqm, cachedWeek1)
        val cacheMatches = cached != null &&
            (override == null ||
                (override.xnm == cached.first.xnm && override.xqm == cached.first.xqm)) &&
            !today.isBefore(cached.second) &&
            today.isBefore(cached.second.plusWeeks(20))

        var semester: Semester
        var week1: LocalDate
        var preFetched: QueryResult? = null

        if (cacheMatches) {
            semester = override ?: cached!!.first
            week1 = cached!!.second
            Log.d(TAG, "cache hit ${semester.xnm}/${semester.xqm} week1=$week1")
        } else if (override != null) {
            semester = override
            preFetched = queryWithRetry(oauthUrl, semester, 1)
            week1 = mondayOf(preFetched.timetable) ?: today
        } else {
            val html = openSession(oauthUrl)
            val page = parseSemester(html)
            val detected = detectByDate(page)
            if (detected != null) {
                semester = detected.first
                preFetched = detected.second
            } else {
                semester = page
                preFetched = queryWithRetry(oauthUrl, semester, 1)
            }
            week1 = mondayOf(preFetched.timetable) ?: today
            Log.d(TAG, "detected ${semester.xnm}/${semester.xqm} week1=$week1")
        }

        val week = forcedWeek
            ?: ((ChronoUnit.WEEKS.between(week1, today).toInt() + 1).coerceIn(1, 30))

        val data = if (forcedWeek == null && week == 1 && preFetched != null) {
            preFetched!!
        } else {
            queryWithRetry(oauthUrl, semester, week)
        }

        val annotated = annotateAdjustments(data.raw, oauthUrl, semester, week)
        val timetable = runCatching { parseTimetable(annotated) }
            .getOrDefault(data.timetable)

        return LoadResult(
            timetable = timetable,
            semester = semester,
            week = week,
            week1 = week1.toString(),
            raw = annotated,
        )
    }

    private data class RegularProfile(
        val weekday: Int,
        val start: Int,
        val end: Int,
        val room: String,
    )

    /**
     * One-off rows use zcd like "第10周". The weekly endpoint only returns the
     * regular row when that class actually occurs in the requested week, so we
     * fetch a few reference weeks to learn the regular slot and room, then mark
     * whether the one-off row changed time or classroom.
     */
    private fun annotateAdjustments(
        raw: String,
        oauthUrl: String,
        semester: Semester,
        week: Int,
    ): String {
        val root = runCatching { JSONObject(raw) }.getOrNull() ?: return raw
        val kb = root.optJSONArray("kbList") ?: return raw

        val profiles = mutableMapOf<String, RegularProfile>()
        fun ingest(obj: JSONObject) {
            val id = obj.optString("jxb_id")
            val zcd = obj.optString("zcd").trim()
            if (id.isBlank() || zcd.startsWith("第")) return
            val periods = parsePeriodRange(obj.optString("jcs")) ?: return
            profiles.putIfAbsent(
                id,
                RegularProfile(
                    weekday = obj.optInt("xqj"),
                    start = periods.first,
                    end = periods.second,
                    room = obj.optString("cdmc").trim(),
                ),
            )
        }

        for (i in 0 until kb.length()) ingest(kb.getJSONObject(i))

        val unknown = mutableSetOf<String>()
        for (i in 0 until kb.length()) {
            val o = kb.getJSONObject(i)
            val id = o.optString("jxb_id")
            if (o.optString("zcd").trim().startsWith("第") &&
                id.isNotBlank() && !profiles.containsKey(id)
            ) {
                unknown.add(id)
            }
        }

        if (unknown.isNotEmpty()) {
            for (reference in listOf(2, 8, 12, 16)) {
                if (reference == week) continue
                if (unknown.all { profiles.containsKey(it) }) break
                val referenceRaw = runCatching {
                    queryWithRetry(oauthUrl, semester, reference).raw
                }.getOrNull() ?: continue
                val referenceRoot = runCatching { JSONObject(referenceRaw) }.getOrNull()
                    ?: continue
                val referenceKb = referenceRoot.optJSONArray("kbList") ?: continue
                for (i in 0 until referenceKb.length()) {
                    ingest(referenceKb.getJSONObject(i))
                }
            }
        }

        for (i in 0 until kb.length()) {
            val o = kb.getJSONObject(i)
            val zcd = o.optString("zcd").trim()
            if (!zcd.startsWith("第")) {
                o.put("adjusted", false)
                o.put("adjustNote", "")
                continue
            }
            val profile = profiles[o.optString("jxb_id")]
            val periods = parsePeriodRange(o.optString("jcs"))
            var adjusted = false
            var note = ""
            if (profile != null && periods != null) {
                val timeChanged = o.optInt("xqj") != profile.weekday ||
                    periods.first != profile.start ||
                    periods.second != profile.end
                val room = o.optString("cdmc").trim()
                val roomChanged = room.isNotBlank() &&
                    profile.room.isNotBlank() &&
                    room != profile.room
                adjusted = timeChanged || roomChanged
                note = when {
                    timeChanged && roomChanged -> "时间、教室调整"
                    timeChanged -> "时间调整"
                    roomChanged -> "教室调整"
                    else -> ""
                }
            }
            o.put("adjusted", adjusted)
            o.put("adjustNote", note)
        }

        return root.toString()
    }

    private fun parseCached(xnm: String, xqm: String, week1: String): Pair<Semester, LocalDate>? {
        if (xnm.isBlank() || xqm.isBlank() || week1.isBlank()) return null
        val monday = runCatching { LocalDate.parse(week1) }.getOrNull() ?: return null
        return Semester(xnm, xqm) to monday
    }

    private fun mondayOf(timetable: Timetable): LocalDate? =
        timetable.weekDates.firstOrNull()
            ?.let { runCatching { LocalDate.parse(it) }.getOrNull() }

    /** GET the OAuth URL, following redirects; returns the final page HTML. */
    private fun openSession(oauthUrl: String): String {
        if (oauthUrl.startsWith("jsessionid:") || oauthUrl.startsWith("cookie:")) {
            val raw = if (oauthUrl.startsWith("jsessionid:")) {
                "JSESSIONID=" + oauthUrl.removePrefix("jsessionid:").trim()
            } else {
                CookieHeader.sanitize(oauthUrl.removePrefix("cookie:").trim())
            }
            if (raw.isEmpty()) throw TokenExpiredException("missing session cookie")
            synchronized(lock) {
                cookieStore.clear()
                for (part in raw.split(';')) {
                    val pair = part.trim()
                    val eq = pair.indexOf('=')
                    if (eq <= 0) continue
                    val name = pair.substring(0, eq).trim()
                    val value = pair.substring(eq + 1).trim()
                    if (name.isEmpty() || value.isEmpty()) continue
                    cookieStore.add(
                        Cookie.Builder()
                            .domain("jwglxt.fjnu.edu.cn")
                            .path("/")
                            .name(name)
                            .value(value)
                            .secure()
                            .httpOnly()
                            .build()
                    )
                }
            }
            persistence?.save(synchronized(lock) { cookieStore.toList() })
            val request = Request.Builder()
                .url(TIMETABLE_PAGE)
                .header("User-Agent", UA)
                .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
                .header("Accept-Language", "zh-CN,zh;q=0.9")
                .build()
            client.newCall(request).execute().use { response ->
                val finalUrl = response.request.url
                if (!finalUrl.toString().contains("xskbcxMobile_cxTimeTableIndex")) {
                    throw TokenExpiredException(
                        "redirect -> ${finalUrl.host}${finalUrl.encodedPath} (${response.code})"
                    )
                }
                val html = response.body?.string().orEmpty()
                return html
            }
        }
        val request = Request.Builder()
            .url(oauthUrl)
            .header("User-Agent", UA)
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            .header("Accept-Language", "zh-CN,zh;q=0.9")
            .build()
        client.newCall(request).execute().use { response ->
            val finalUrl = response.request.url
            val path = finalUrl.encodedPath
            val expiredPage = path.contains("error.html") ||
                path.contains("login_slogin") ||
                path.contains("login.html")
            if (!response.isSuccessful) {
                if (expiredPage || isSessionExpiredStatus(response.code)) {
                    throw TokenExpiredException(
                        "workbench expired -> ${finalUrl.host}$path (${response.code})"
                    )
                }
                throw IOException("HTTP ${response.code}")
            }
            Log.d(TAG, "GET ${response.code} ${finalUrl.host}$path")
            if (expiredPage || !finalUrl.toString().contains("xskbcxMobile_cxTimeTableIndex")) {
                throw TokenExpiredException(
                    "redirect -> ${finalUrl.host}$path (${response.code})"
                )
            }
            return response.body?.string().orEmpty()
        }
    }

    private fun queryWithRetry(oauthUrl: String, semester: Semester, week: Int): QueryResult {
        if (synchronized(lock) { cookieStore.isEmpty() }) openSession(oauthUrl)
        return try {
            query(semester, week)
        } catch (e: TokenExpiredException) {
            Log.d(TAG, "session expired, re-minting")
            synchronized(lock) { cookieStore.clear() }
            persistence?.save(emptyList())
            openSession(oauthUrl)
            query(semester, week)
        }
    }

    private fun query(semester: Semester, week: Int): QueryResult {
        val form = FormBody.Builder()
            .add("xnm", semester.xnm)
            .add("xqm", semester.xqm)
            .add("kblx", "1")
            .add("doType", "app")
            .add("zs", week.toString())
            .build()

        val request = Request.Builder()
            .url(TIMETABLE_ENDPOINT)
            .post(form)
            .header("User-Agent", UA)
            .header("Accept", "*/*")
            .header("Accept-Language", "zh-CN,zh;q=0.9")
            .header("X-Requested-With", "XMLHttpRequest")
            .header("Origin", "https://jwglxt.fjnu.edu.cn")
            .header("Referer", TIMETABLE_PAGE)
            .build()

        client.newCall(request).execute().use { response ->
            if (!response.isSuccessful) {
                // jwglxt answers 901 (empty body) when the school session is
                // missing or stale; rebuild the session from the token instead
                // of surfacing a misleading "HTTP 901" error.
                if (isSessionExpiredStatus(response.code)) {
                    throw TokenExpiredException("timetable api ${response.code}")
                }
                throw IOException("HTTP ${response.code}")
            }
            val text = response.body?.string().orEmpty()
            Log.d(
                TAG,
                "POST ${response.code} ct=${response.header("Content-Type")} len=${text.length}",
            )
            if (text.trimStart().startsWith("<")) {
                throw TokenExpiredException("html response from timetable api")
            }
            val trimmed = text.trim()
            if (trimmed.isEmpty() || trimmed == "null") {
                // Off-campus networks and captive portals often answer with an
                // empty body or a bare null instead of an error status.
                throw IOException("教务没有返回课表数据（可能不在校园网）")
            }
            return QueryResult(parseTimetable(text), text)
        }
    }

    private fun isSessionExpiredStatus(code: Int): Boolean =
        code == 401 || code == 403 || code == 404 || code == 901

    /**
     * The page's hidden xnm/xqm point at the default (often next) semester.
     * Pick the candidate whose week 1 range actually contains today.
     */
    private fun detectByDate(page: Semester): Pair<Semester, QueryResult>? {
        val today = LocalDate.now()
        val nextYear = page.xnm.toIntOrNull()?.plus(1)?.toString()
        val candidates = buildList {
            add(page)
            add(Semester(page.xnm, "3"))
            add(Semester(page.xnm, "12"))
            add(Semester(page.xnm, "16"))
            if (nextYear != null) add(Semester(nextYear, "3"))
        }.distinct()

        for (candidate in candidates) {
            val result = try {
                query(candidate, 1)
            } catch (e: TokenExpiredException) {
                throw e
            } catch (e: Exception) {
                continue
            }
            val monday = mondayOf(result.timetable) ?: continue
            if (!today.isBefore(monday) && today.isBefore(monday.plusWeeks(20))) {
                Log.d(TAG, "detected by date ${candidate.xnm}/${candidate.xqm}")
                return candidate to result
            }
        }
        return null
    }

    /**
     * The timetable page carries the default semester in hidden inputs:
     *   <input type="hidden" name="xnm" id="xnm_hide" value="2026">
     *   <input type="hidden" name="xqm" id="xqm_hide" value="3">
     */
    private fun parseSemester(html: String): Semester {
        fun hidden(id: String, name: String): String? =
            Regex("""id="$id"[^>]*value="([^"]+)"""")
                .find(html)?.groupValues?.get(1)
                ?: Regex("""name="$name"[^>]*value="([^"]+)"""")
                    .find(html)?.groupValues?.get(1)

        return Semester(
            xnm = hidden("xnm_hide", "xnm") ?: "",
            xqm = hidden("xqm_hide", "xqm") ?: "",
        )
    }
}

private fun parsePeriodRange(jcs: String): Pair<Int, Int>? {
    val digits = Regex("""(\d+)\s*-\s*(\d+)""").find(jcs)
    val start = (digits?.groupValues?.get(1) ?: jcs.takeWhile { it.isDigit() })
        .toIntOrNull() ?: return null
    val end = digits?.groupValues?.get(2)?.toIntOrNull() ?: start
    return start to end
}

fun parseTimetable(text: String): Timetable {
    val root = JSONObject(text)
    val xs = root.optJSONObject("xsxx") ?: JSONObject()

    val dates = mutableListOf<String>()
    root.optJSONArray("rqazcList")?.let { arr ->
        for (i in 0 until arr.length()) {
            dates.add(arr.getJSONObject(i).optString("rq"))
        }
    }

    val courses = mutableListOf<Course>()
    val kb = root.optJSONArray("kbList")
    if (kb != null) {
        for (i in 0 until kb.length()) {
            val o = kb.getJSONObject(i)
            val (start, end) = parsePeriodRange(o.optString("jcs")) ?: continue
            courses.add(
                Course(
                    name = o.optString("kcmc"),
                    weekday = o.optInt("xqj"),
                    startPeriod = start,
                    endPeriod = end,
                    weeks = parseWeeks(o.optString("zcd")),
                    room = o.optString("cdmc"),
                    teacher = o.optString("xm"),
                    className = o.optString("jxbmc"),
                    adjusted = o.optBoolean("adjusted", false),
                    adjustNote = o.optString("adjustNote"),
                )
            )
        }
    }

    return Timetable(
        student = xs.optString("XM"),
        year = xs.optString("XNMC"),
        term = xs.optString("XQMMC"),
        weekDates = dates,
        courses = courses,
    )
}