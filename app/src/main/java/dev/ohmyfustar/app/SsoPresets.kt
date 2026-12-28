package dev.ohmyfustar.app

import dev.ohmyfustar.login.SsoConfig
import dev.ohmyfustar.login.SsoResultKind

object SsoPresets {
    val Timetable = SsoConfig(
        appId = "37",
        redirectUri = "https://jwglxt.fjnu.edu.cn/jwglxt/auth/auth_cxKbxs.html",
        resultKind = SsoResultKind.Cookie,
        cookieHost = "jwglxt.fjnu.edu.cn",
        successPath = "xskbcxMobile_cxTimeTableIndex",
    )
}
