package com.netmanager.app

class RustBridge {
    companion object {
        init {
            System.loadLibrary("net_manager_core")
        }
    }

    external fun connectRouter(
        routerType: String,
        gatewayIp: String,
        username: String,
        password: String
    ): String

    external fun getWifiDetails(
        routerType: String,
        gatewayIp: String,
        username: String,
        password: String,
        localSsid: String
    ): String

    external fun listConnectedDevices(
        routerType: String,
        gatewayIp: String,
        username: String,
        password: String
    ): String

    external fun toggleBlockDevice(
        routerType: String,
        gatewayIp: String,
        username: String,
        password: String,
        macAddress: String,
        ipAddress: String,
        block: Boolean
    ): String

    external fun setDeviceSpeedLimit(
        routerType: String,
        gatewayIp: String,
        username: String,
        password: String,
        ipAddress: String,
        macAddress: String,
        downloadKbps: Int,
        uploadKbps: Int
    ): String
}
