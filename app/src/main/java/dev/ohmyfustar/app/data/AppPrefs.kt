package dev.ohmyfustar.app.data

import android.content.Context
import android.content.SharedPreferences
import dev.ohmyfustar.login.SecurePrefs

/**
 * All app state (token, cookies, timetable cache, reminder settings) lives in
 * an [androidx.security.crypto.EncryptedSharedPreferences] managed by
 * [SecurePrefs]. The legacy plaintext file with the same name is migrated on
 * first access and then erased.
 */
object AppPrefs {
    const val NAME = "ohmyfustar"

    fun get(context: Context): SharedPreferences = SecurePrefs.get(context, NAME)
}
