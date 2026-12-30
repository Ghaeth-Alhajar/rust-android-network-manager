package com.netmanager.app

data class LocalNetworkSnapshot(
    val isConnected: Boolean,
    val ssid: String,
    val localIp: String,
    val gatewayIp: String,
    val linkSpeedMbps: Int,
    val rssiDbm: Int,
    val frequencyMhz: Int
)

data class NetworkDevice(
    val ip: String,
    val mac: String,
    val hostname: String,
    val isBlocked: Boolean,
    val downloadLimitKbps: Int,
    val uploadLimitKbps: Int,
    val statusText: String
)
