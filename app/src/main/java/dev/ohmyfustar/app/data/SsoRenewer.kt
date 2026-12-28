package dev.ohmyfustar.app.data

import dev.ohmyfustar.login.CookieHeader
import java.net.URLEncoder
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.HttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request

/**
 * Re-authorize the timetable with the stored unified-auth (org.app) session,
 * returning a fresh jwglxt cookie header, or null when the SSO session is dead.
 */
class SsoRenewer(
    private val client: OkHttpClient = OkHttpClient(),
) {
    fun renew(ssoCookie: String): String? {
        val cleanSso = CookieHeader.sanitize(ssoCookie)
        if (cleanSso.isBlank()) return null
        val jar = mutableListOf<Cookie>()
        val cookieJar = object : CookieJar {
            override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
                jar.addAll(cookies)
            }

            override fun loadForRequest(url: HttpUrl): List<Cookie> = jar
        }
        val redirect = URLEncoder.encode(
            "https://jwglxt.fjnu.edu.cn/jwglxt/auth/auth_cxKbxs.html",
            "UTF-8",
        )
        val url = "https://org.app.fjnu.edu.cn/openplatform/oauth3/authorize" +
            "?appId=37&redirectUri=$redirect&responseType=code" +
            "&scope=user_info&state=renew"
        val request = Request.Builder()
            .url(url)
            .header("Cookie", cleanSso)
            .header("User-Agent", UA)
            .build()
        return try {
            client.newBuilder().cookieJar(cookieJar).build()
                .newCall(request).execute().use { response ->
                    if (!response.isSuccessful) return null
                    val finalUrl = response.request.url
                    if (finalUrl.host != "jwglxt.fjnu.edu.cn" ||
                        finalUrl.encodedPath.contains("login", ignoreCase = true)
                    ) {
                        return null
                    }
                    val header = CookieHeader.sanitize(
                        jar.filter { it.domain.contains("jwglxt.fjnu.edu.cn") }
                            .joinToString("; ") { "${it.name}=${it.value}" },
                    )
                    if (CookieHeader.has(header, "JSESSIONID")) header else null
                }
        } catch (e: Exception) {
            null
        }
    }

    companion object {
        private const val UA =
            "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/120 Mobile Safari/537.36"
    }
}
