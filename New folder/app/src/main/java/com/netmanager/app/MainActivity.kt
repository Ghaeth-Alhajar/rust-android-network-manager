package com.netmanager.app

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.os.Bundle
import android.view.LayoutInflater
import android.view.View
import android.widget.ArrayAdapter
import android.widget.Spinner
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AlertDialog
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.lifecycle.lifecycleScope
import androidx.recyclerview.widget.LinearLayoutManager
import androidx.recyclerview.widget.RecyclerView
import com.google.android.material.button.MaterialButton
import com.google.android.material.progressindicator.LinearProgressIndicator
import com.google.android.material.textfield.TextInputEditText
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

class MainActivity : AppCompatActivity() {

    private val rustBridge = RustBridge()
    private lateinit var deviceAdapter: DeviceAdapter

    private lateinit var progressBar: LinearProgressIndicator
    private lateinit var tvLocalSsid: TextView
    private lateinit var tvLocalIp: TextView
    private lateinit var tvLocalSignal: TextView
    private lateinit var spinnerRouterType: Spinner
    private lateinit var etGatewayIp: TextInputEditText
    private lateinit var etUsername: TextInputEditText
    private lateinit var etPassword: TextInputEditText
    private lateinit var tvWifiPasswordValue: TextView
    private lateinit var tvWifiSecurityValue: TextView
    private lateinit var tvDevicesHeader: TextView

    private var currentWifiPassword: String = ""
    private var isWifiPasswordVisible: Boolean = false
    private var currentLocalSsid: String = ""

    private val routerTypeKeys = listOf("demo", "mikrotik", "openwrt", "lan_scan")
    private val routerTypeLabels = listOf(
        "وضع المحاكاة التجريبي (تجربة فورية)",
        "راوتر MikroTik (RouterOS v7 REST)",
        "راوتر OpenWrt (ubus JSON-RPC)",
        "فحص الشبكة المحلية العام (أي راوتر)"
    )

    private val locationPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions()
    ) {
        refreshLocalWifiUI(autoFetchRouter = true)
    }

    private var networkCallbackRegistered = false
    private val wifiNetworkCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            runOnUiThread {
                refreshLocalWifiUI(autoFetchRouter = false)
            }
        }

        override fun onLost(network: Network) {
            runOnUiThread {
                refreshLocalWifiUI(autoFetchRouter = false)
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)

        bindViews()
        setupSpinner()
        setupRecyclerView()
        setupClickListeners()
        requestLocationPermissionIfNeeded()
    }

    override fun onStart() {
        super.onStart()
        registerWifiMonitor()
    }

    override fun onStop() {
        super.onStop()
        unregisterWifiMonitor()
    }

    private fun bindViews() {
        progressBar = findViewById(R.id.progressBar)
        tvLocalSsid = findViewById(R.id.tvLocalSsid)
        tvLocalIp = findViewById(R.id.tvLocalIp)
        tvLocalSignal = findViewById(R.id.tvLocalSignal)
        spinnerRouterType = findViewById(R.id.spinnerRouterType)
        etGatewayIp = findViewById(R.id.etGatewayIp)
        etUsername = findViewById(R.id.etUsername)
        etPassword = findViewById(R.id.etPassword)
        tvWifiPasswordValue = findViewById(R.id.tvWifiPasswordValue)
        tvWifiSecurityValue = findViewById(R.id.tvWifiSecurityValue)
        tvDevicesHeader = findViewById(R.id.tvDevicesHeader)
    }

    private fun setupSpinner() {
        val adapter = ArrayAdapter(
            this,
            android.R.layout.simple_spinner_item,
            routerTypeLabels
        )
        adapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item)
        spinnerRouterType.adapter = adapter
    }

    private fun setupRecyclerView() {
        val rvDevices: RecyclerView = findViewById(R.id.rvDevices)
        deviceAdapter = DeviceAdapter(
            onToggleBlock = { device -> performToggleBlock(device) },
            onConfigureSpeed = { device -> showSpeedLimitDialog(device) }
        )
        rvDevices.layoutManager = LinearLayoutManager(this)
        rvDevices.adapter = deviceAdapter
    }

    private fun setupClickListeners() {
        findViewById<MaterialButton>(R.id.btnRefreshLocal).setOnClickListener {
            refreshLocalWifiUI(autoFetchRouter = false)
        }

        findViewById<MaterialButton>(R.id.btnOpenRouterWeb).setOnClickListener {
            val gw = etGatewayIp.text?.toString()?.trim().orEmpty().ifBlank { "192.168.1.1" }
            val url = if (gw.startsWith("http")) gw else "http://$gw"
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        }

        findViewById<MaterialButton>(R.id.btnConnectAndFetch).setOnClickListener {
            connectAndLoadAll()
        }

        findViewById<MaterialButton>(R.id.btnRefreshDevices).setOnClickListener {
            loadConnectedDevicesOnly()
        }

        findViewById<MaterialButton>(R.id.btnToggleShowWifiPass).setOnClickListener {
            if (currentWifiPassword.isBlank()) {
                Toast.makeText(this, "اضغط اتصال أولاً لجلب كلمة المرور", Toast.LENGTH_SHORT).show()
            } else {
                isWifiPasswordVisible = !isWifiPasswordVisible
                updateWifiPasswordLabel()
            }
        }

        findViewById<MaterialButton>(R.id.btnCopyWifiPass).setOnClickListener {
            if (currentWifiPassword.isBlank()) {
                Toast.makeText(this, "لا توجد كلمة مرور لنسخها بعد", Toast.LENGTH_SHORT).show()
            } else {
                val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                clipboard.setPrimaryClip(ClipData.newPlainText("WiFi Password", currentWifiPassword))
                Toast.makeText(this, "تم نسخ كلمة مرور الشبكة", Toast.LENGTH_SHORT).show()
            }
        }
    }

    private fun requestLocationPermissionIfNeeded() {
        val granted = ContextCompat.checkSelfPermission(
            this,
            Manifest.permission.ACCESS_FINE_LOCATION
        ) == PackageManager.PERMISSION_GRANTED

        if (granted) {
            refreshLocalWifiUI(autoFetchRouter = true)
        } else {
            locationPermissionLauncher.launch(
                arrayOf(
                    Manifest.permission.ACCESS_FINE_LOCATION,
                    Manifest.permission.ACCESS_COARSE_LOCATION
                )
            )
        }
    }

    private fun registerWifiMonitor() {
        if (networkCallbackRegistered) return
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val request = NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .build()
        try {
            cm.registerNetworkCallback(request, wifiNetworkCallback)
            networkCallbackRegistered = true
        } catch (_: Exception) {
        }
    }

    private fun unregisterWifiMonitor() {
        if (!networkCallbackRegistered) return
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        try {
            cm.unregisterNetworkCallback(wifiNetworkCallback)
        } catch (_: Exception) {
        }
        networkCallbackRegistered = false
    }

    private fun selectedRouterType(): String {
        val idx = spinnerRouterType.selectedItemPosition
        return routerTypeKeys.getOrElse(idx) { "demo" }
    }

    private fun refreshLocalWifiUI(autoFetchRouter: Boolean) {
        val snap = LocalWifiHelper.readCurrentWifi(this)
        currentLocalSsid = snap.ssid
        tvLocalSsid.text = "اسم الشبكة: ${snap.ssid}"
        tvLocalIp.text = "هاتفك: ${snap.localIp}  |  بوابة الراوتر: ${snap.gatewayIp}"

        val band = when {
            snap.frequencyMhz >= 5900 -> "6 GHz"
            snap.frequencyMhz >= 4900 -> "5 GHz"
            snap.frequencyMhz >= 2400 -> "2.4 GHz"
            else -> "--"
        }
        tvLocalSignal.text = "سرعة الربط: ${snap.linkSpeedMbps} Mbps  |  التردد: $band  |  الإشارة: ${snap.rssiDbm} dBm"

        if (snap.gatewayIp.isNotBlank() && snap.gatewayIp != "غير متاح") {
            etGatewayIp.setText(snap.gatewayIp)
        }

        if (autoFetchRouter) {
            connectAndLoadAll()
        }
    }

    private fun updateWifiPasswordLabel() {
        val shown = if (isWifiPasswordVisible) currentWifiPassword else "••••••••••••"
        tvWifiPasswordValue.text = "كلمة مرور الواي فاي: $shown"
    }

    private fun setLoading(loading: Boolean) {
        progressBar.visibility = if (loading) View.VISIBLE else View.GONE
    }

    private fun connectAndLoadAll() {
        val rType = selectedRouterType()
        val gateway = etGatewayIp.text?.toString()?.trim().orEmpty().ifBlank { "192.168.1.1" }
        val user = etUsername.text?.toString()?.trim().orEmpty()
        val pass = etPassword.text?.toString().orEmpty()

        setLoading(true)
        lifecycleScope.launch {
            val connectJson = withContext(Dispatchers.IO) {
                rustBridge.connectRouter(rType, gateway, user, pass)
            }
            val connectObj = JSONObject(connectJson)
            if (!connectObj.optBoolean("success", false)) {
                setLoading(false)
                Toast.makeText(
                    this@MainActivity,
                    connectObj.optString("message", "فشل الاتصال"),
                    Toast.LENGTH_LONG
                ).show()
                return@launch
            }

            val wifiJson = withContext(Dispatchers.IO) {
                rustBridge.getWifiDetails(rType, gateway, user, pass, currentLocalSsid)
            }
            val wifiObj = JSONObject(wifiJson)
            if (wifiObj.optBoolean("success", false)) {
                currentWifiPassword = wifiObj.optString("password", "")
                isWifiPasswordVisible = true
                updateWifiPasswordLabel()
                val sec = wifiObj.optString("security", "")
                val note = wifiObj.optString("note", "")
                tvWifiSecurityValue.text = "التشفير: $sec  |  $note"
            }

            val devicesJson = withContext(Dispatchers.IO) {
                rustBridge.listConnectedDevices(rType, gateway, user, pass)
            }
            applyDevicesResponse(devicesJson)
            setLoading(false)
        }
    }

    private fun loadConnectedDevicesOnly() {
        val rType = selectedRouterType()
        val gateway = etGatewayIp.text?.toString()?.trim().orEmpty().ifBlank { "192.168.1.1" }
        val user = etUsername.text?.toString()?.trim().orEmpty()
        val pass = etPassword.text?.toString().orEmpty()

        setLoading(true)
        lifecycleScope.launch {
            val devicesJson = withContext(Dispatchers.IO) {
                rustBridge.listConnectedDevices(rType, gateway, user, pass)
            }
            applyDevicesResponse(devicesJson)
            setLoading(false)
        }
    }

    private fun applyDevicesResponse(rawJson: String) {
        val obj = JSONObject(rawJson)
        val msg = obj.optString("message", "")
        if (!obj.optBoolean("success", false)) {
            Toast.makeText(this, msg, Toast.LENGTH_LONG).show()
            return
        }

        val arr = obj.optJSONArray("devices")
        val list = mutableListOf<NetworkDevice>()
        if (arr != null) {
            for (i in 0 until arr.length()) {
                val d = arr.getJSONObject(i)
                list.add(
                    NetworkDevice(
                        ip = d.optString("ip"),
                        mac = d.optString("mac"),
                        hostname = d.optString("hostname", "جهاز متصل"),
                        isBlocked = d.optBoolean("is_blocked", false),
                        downloadLimitKbps = d.optInt("download_limit_kbps", 0),
                        uploadLimitKbps = d.optInt("upload_limit_kbps", 0),
                        statusText = d.optString("status_text", "متصل")
                    )
                )
            }
        }
        tvDevicesHeader.text = "الأجهزة المتصلة بالشبكة (${list.size})"
        deviceAdapter.submitList(list)
        if (msg.isNotBlank()) {
            Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()
        }
    }

    private fun performToggleBlock(device: NetworkDevice) {
        val rType = selectedRouterType()
        val gateway = etGatewayIp.text?.toString()?.trim().orEmpty().ifBlank { "192.168.1.1" }
        val user = etUsername.text?.toString()?.trim().orEmpty()
        val pass = etPassword.text?.toString().orEmpty()
        val targetBlock = !device.isBlocked

        setLoading(true)
        lifecycleScope.launch {
            val resJson = withContext(Dispatchers.IO) {
                rustBridge.toggleBlockDevice(
                    rType,
                    gateway,
                    user,
                    pass,
                    device.mac,
                    device.ip,
                    targetBlock
                )
            }
            val resObj = JSONObject(resJson)
            Toast.makeText(
                this@MainActivity,
                resObj.optString("message", ""),
                Toast.LENGTH_LONG
            ).show()

            if (resObj.optBoolean("success", false)) {
                val devicesJson = withContext(Dispatchers.IO) {
                    rustBridge.listConnectedDevices(rType, gateway, user, pass)
                }
                applyDevicesResponse(devicesJson)
            }
            setLoading(false)
        }
    }

    private fun showSpeedLimitDialog(device: NetworkDevice) {
        val dialogView = LayoutInflater.from(this).inflate(R.layout.dialog_speed_limit, null)
        val tvTitle: TextView = dialogView.findViewById(R.id.tvDialogDeviceTitle)
        val etDown: TextInputEditText = dialogView.findViewById(R.id.etCustomDownload)
        val etUp: TextInputEditText = dialogView.findViewById(R.id.etCustomUpload)

        tvTitle.text = "تحديد سرعة: ${device.hostname} (${device.ip})"
        if (device.downloadLimitKbps > 0) etDown.setText(device.downloadLimitKbps.toString())
        if (device.uploadLimitKbps > 0) etUp.setText(device.uploadLimitKbps.toString())

        dialogView.findViewById<MaterialButton>(R.id.btnPreset512k).setOnClickListener {
            etDown.setText("512")
            etUp.setText("256")
        }
        dialogView.findViewById<MaterialButton>(R.id.btnPreset1m).setOnClickListener {
            etDown.setText("1024")
            etUp.setText("512")
        }
        dialogView.findViewById<MaterialButton>(R.id.btnPreset2m).setOnClickListener {
            etDown.setText("2048")
            etUp.setText("1024")
        }
        dialogView.findViewById<MaterialButton>(R.id.btnPreset5m).setOnClickListener {
            etDown.setText("5120")
            etUp.setText("2048")
        }

        AlertDialog.Builder(this)
            .setView(dialogView)
            .setPositiveButton("تطبيق السرعة") { _, _ ->
                val down = etDown.text?.toString()?.toIntOrNull() ?: 1024
                val up = etUp.text?.toString()?.toIntOrNull() ?: 512
                applySpeedLimit(device, down, up)
            }
            .setNeutralButton("إلغاء التحديد (سرعة كاملة)") { _, _ ->
                applySpeedLimit(device, 0, 0)
            }
            .setNegativeButton("إغلاق", null)
            .show()
    }

    private fun applySpeedLimit(device: NetworkDevice, downKbps: Int, upKbps: Int) {
        val rType = selectedRouterType()
        val gateway = etGatewayIp.text?.toString()?.trim().orEmpty().ifBlank { "192.168.1.1" }
        val user = etUsername.text?.toString()?.trim().orEmpty()
        val pass = etPassword.text?.toString().orEmpty()

        setLoading(true)
        lifecycleScope.launch {
            val resJson = withContext(Dispatchers.IO) {
                rustBridge.setDeviceSpeedLimit(
                    rType,
                    gateway,
                    user,
                    pass,
                    device.ip,
                    device.mac,
                    downKbps,
                    upKbps
                )
            }
            val resObj = JSONObject(resJson)
            Toast.makeText(
                this@MainActivity,
                resObj.optString("message", ""),
                Toast.LENGTH_LONG
            ).show()

            if (resObj.optBoolean("success", false)) {
                val devicesJson = withContext(Dispatchers.IO) {
                    rustBridge.listConnectedDevices(rType, gateway, user, pass)
                }
                applyDevicesResponse(devicesJson)
            }
            setLoading(false)
        }
    }
}
