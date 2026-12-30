package com.netmanager.app

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.wifi.WifiManager
import java.net.Inet4Address
import java.util.Locale

object LocalWifiHelper {

    @Suppress("DEPRECATION")
    fun readCurrentWifi(context: Context): LocalNetworkSnapshot {
        val appCtx = context.applicationContext
        val cm = appCtx.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val wm = appCtx.getSystemService(Context.WIFI_SERVICE) as WifiManager

        val activeNetwork = cm.activeNetwork
        val caps = activeNetwork?.let { cm.getNetworkCapabilities(it) }
        val isWifi = caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
        val isConnected = caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true || isWifi

        val wifiInfo = wm.connectionInfo
        val rawSsid = wifiInfo?.ssid?.removePrefix(""")?.removeSuffix(""") ?: ""
        val cleanSsid = if (rawSsid.isBlank() || rawSsid.contains("unknown ssid", ignoreCase = true)) {
            if (isWifi) "شبكة واي فاي متصلة (امنح إذن الموقع لعرض الاسم)" else "غير متصل بالواي فاي"
        } else {
            rawSsid
        }

        // استخراج عنوان IP المحلي وعنوان البوابة عبر LinkProperties الحديث مع بديل DhcpInfo
        var localIp = ""
        var gatewayIp = ""

        val linkProps = activeNetwork?.let { cm.getLinkProperties(it) }
        if (linkProps != null) {
            for (addr in linkProps.linkAddresses) {
                val inet = addr.address
                if (inet is Inet4Address && !inet.isLoopbackAddress) {
                    localIp = inet.hostAddress ?: ""
                    break
                }
            }
            for (route in linkProps.routes) {
                val gw = route.gateway
                if (route.isDefaultRoute && gw is Inet4Address && !gw.isLoopbackAddress) {
                    gatewayIp = gw.hostAddress ?: ""
                    break
                }
            }
        }

        val dhcp = wm.dhcpInfo
        if (localIp.isBlank() && dhcp != null && dhcp.ipAddress != 0) {
            localIp = intToIp(dhcp.ipAddress)
        }
        if (gatewayIp.isBlank() && dhcp != null && dhcp.gateway != 0) {
            gatewayIp = intToIp(dhcp.gateway)
        }

        if (localIp.isBlank()) localIp = "غير متاح"
        if (gatewayIp.isBlank()) gatewayIp = "192.168.1.1"

        return LocalNetworkSnapshot(
            isConnected = isConnected,
            ssid = cleanSsid,
            localIp = localIp,
            gatewayIp = gatewayIp,
            linkSpeedMbps = wifiInfo?.linkSpeed ?: 0,
            rssiDbm = wifiInfo?.rssi ?: 0,
            frequencyMhz = wifiInfo?.frequency ?: 0
        )
    }

    private fun intToIp(ip: Int): String {
        return String.format(
            Locale.US,
            "%d.%d.%d.%d",
            ip and 0xff,
            ip shr 8 and 0xff,
            ip shr 16 and 0xff,
            ip shr 24 and 0xff
        )
    }
}
