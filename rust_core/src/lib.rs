use jni::objects::{JObject, JString};
use jni::sys::{jboolean, jint, jstring};
use jni::JNIEnv;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio::sync::Semaphore;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceItem {
    pub ip: String,
    pub mac: String,
    pub hostname: String,
    pub is_blocked: bool,
    pub download_limit_kbps: u32,
    pub upload_limit_kbps: u32,
    pub status_text: String,
}

struct DemoRouterState {
    wifi_password: String,
    devices: Vec<DeviceItem>,
}

fn format_status(is_blocked: bool, down_kbps: u32, up_kbps: u32) -> String {
    if is_blocked {
        "محظور (مفصول عن الإنترنت)".to_string()
    } else if down_kbps > 0 || up_kbps > 0 {
        format!("محدد السرعة ({}↓ / {}↑ Kbps)", down_kbps, up_kbps)
    } else {
        "متصل - سرعة كاملة".to_string()
    }
}

fn demo_state() -> &'static Mutex<DemoRouterState> {
    static STATE: OnceLock<Mutex<DemoRouterState>> = OnceLock::new();
    STATE.get_or_init(|| {
        let devices = vec![
            DeviceItem {
                ip: "192.168.1.10".to_string(),
                mac: "A4:83:E7:2B:11:90".to_string(),
                hostname: "Galaxy-S24-Ultra".to_string(),
                is_blocked: false,
                download_limit_kbps: 0,
                upload_limit_kbps: 0,
                status_text: format_status(false, 0, 0),
            },
            DeviceItem {
                ip: "192.168.1.14".to_string(),
                mac: "3C:22:FB:89:4A:12".to_string(),
                hostname: "MacBook-Pro-LivingRoom".to_string(),
                is_blocked: false,
                download_limit_kbps: 0,
                upload_limit_kbps: 0,
                status_text: format_status(false, 0, 0),
            },
            DeviceItem {
                ip: "192.168.1.21".to_string(),
                mac: "70:85:C2:55:19:F4".to_string(),
                hostname: "LG-Smart-TV-4K".to_string(),
                is_blocked: false,
                download_limit_kbps: 2048,
                upload_limit_kbps: 1024,
                status_text: format_status(false, 2048, 1024),
            },
            DeviceItem {
                ip: "192.168.1.33".to_string(),
                mac: "B8:27:EB:9D:30:01".to_string(),
                hostname: "PlayStation-5".to_string(),
                is_blocked: false,
                download_limit_kbps: 0,
                upload_limit_kbps: 0,
                status_text: format_status(false, 0, 0),
            },
            DeviceItem {
                ip: "192.168.1.45".to_string(),
                mac: "DC:A6:32:18:7C:BE".to_string(),
                hostname: "Guest-Phone".to_string(),
                is_blocked: true,
                download_limit_kbps: 0,
                upload_limit_kbps: 0,
                status_text: format_status(true, 0, 0),
            },
        ];
        Mutex::new(DemoRouterState {
            wifi_password: "HomeFiber@2026".to_string(),
            devices,
        })
    })
}

fn runtime() -> Result<&'static Runtime, String> {
    static RT: OnceLock<Result<Runtime, String>> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .map_err(|e| format!("فشل تهيئة محرك الشبكة: {}", e))
    })
    .as_ref()
    .map_err(|e| e.clone())
}

fn build_http_client(timeout_secs: u64) -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .danger_accept_invalid_certs(true)
        .build()
        .map_err(|e| format!("خطأ في تهيئة عميل HTTP: {}", e))
}

fn normalize_gateway_host(gateway: &str) -> String {
    let trimmed = gateway.trim();
    let without_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    let host = without_scheme
        .split('/')
        .next()
        .unwrap_or("192.168.1.1")
        .trim();
    if host.is_empty() {
        "192.168.1.1".to_string()
    } else {
        host.to_string()
    }
}

fn jstr_to_string(env: &mut JNIEnv<'_>, input: &JString<'_>) -> String {
    env.get_string(input).map(Into::into).unwrap_or_default()
}

fn value_to_jstring<'local>(env: &mut JNIEnv<'local>, val: &Value) -> jstring {
    let text = serde_json::to_string(val).unwrap_or_else(|_| {
        r#"{"success":false,"message":"خطأ في تحويل استجابة JSON"}"#.to_string()
    });
    match env.new_string(&text) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

// ============================================================================
// MikroTik RouterOS v7 REST API Helpers
// ============================================================================

async fn mikrotik_base_url(
    client: &Client,
    host: &str,
    user: &str,
    pass: &str,
) -> Result<String, String> {
    for scheme in ["http", "https"] {
        let base = format!("{}://{}/rest", scheme, host);
        let test_url = format!("{}/system/resource", base);
        if let Ok(resp) = client
            .get(&test_url)
            .basic_auth(user, Some(pass))
            .send()
            .await
        {
            if resp.status().is_success() {
                return Ok(base);
            } else if resp.status().as_u16() == 401 {
                return Err("بيانات دخول الراوتر (اسم المستخدم أو كلمة المرور) غير صحيحة".to_string());
            }
        }
    }
    Err(format!(
        "تعذر الوصول إلى واجهة RouterOS REST على البوابة {} (تأكد من تفعيل خدمة www/www-ssl في RouterOS v7)",
        host
    ))
}

async fn mikrotik_connect(host: &str, user: &str, pass: &str) -> Result<Value, String> {
    let client = build_http_client(7)?;
    let base = mikrotik_base_url(&client, host, user, pass).await?;
    let resp: Value = client
        .get(format!("{}/system/resource", base))
        .basic_auth(user, Some(pass))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let board = resp["board-name"].as_str().unwrap_or("MikroTik");
    let version = resp["version"].as_str().unwrap_or("v7");
    Ok(json!({
        "success": true,
        "message": format!("متصل بنجاح براوتر {} (RouterOS {})", board, version),
        "router_model": format!("{} ({})", board, version)
    }))
}

async fn mikrotik_wifi_details(
    host: &str,
    user: &str,
    pass: &str,
    local_ssid: &str,
) -> Result<Value, String> {
    let client = build_http_client(7)?;
    let base = mikrotik_base_url(&client, host, user, pass).await?;

    // المحاولة الأولى: باقة WiFi الحديثة في RouterOS v7 (/interface/wifi)
    if let Ok(resp) = client
        .get(format!("{}/interface/wifi", base))
        .basic_auth(user, Some(pass))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(arr) = resp.json::<Vec<Value>>().await {
                if let Some(first) = arr.first() {
                    let ssid = first["configuration.ssid"]
                        .as_str()
                        .or_else(|| first["ssid"].as_str())
                        .unwrap_or(if local_ssid.is_empty() { "MikroTik_WiFi" } else { local_ssid });
                    let passphrase = first["security.passphrase"]
                        .as_str()
                        .or_else(|| first["passphrase"].as_str())
                        .unwrap_or("غير متاح أو شبكة مفتوحة");
                    return Ok(json!({
                        "success": true,
                        "ssid": ssid,
                        "password": passphrase,
                        "security": "WPA2/WPA3-PSK (RouterOS WiFi)",
                        "gateway_ip": host,
                        "note": "تم الجلب من واجهة MikroTik REST"
                    }));
                }
            }
        }
    }

    // المحاولة الثانية: واجهة Wireless الكلاسيكية (/interface/wireless + security-profiles)
    let wl_resp = client
        .get(format!("{}/interface/wireless", base))
        .basic_auth(user, Some(pass))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    let mut ssid = if local_ssid.is_empty() {
        "MikroTik".to_string()
    } else {
        local_ssid.to_string()
    };
    let mut profile_name = "default".to_string();

    if wl_resp.status().is_success() {
        if let Ok(arr) = wl_resp.json::<Vec<Value>>().await {
            if let Some(first) = arr.first() {
                if let Some(s) = first["ssid"].as_str() {
                    ssid = s.to_string();
                }
                if let Some(p) = first["security-profile"].as_str() {
                    profile_name = p.to_string();
                }
            }
        }
    }

    let mut wifi_pass = "غير محدد".to_string();
    if let Ok(sec_resp) = client
        .get(format!("{}/interface/wireless/security-profiles", base))
        .basic_auth(user, Some(pass))
        .send()
        .await
    {
        if let Ok(profiles) = sec_resp.json::<Vec<Value>>().await {
            for prof in profiles {
                if prof["name"].as_str() == Some(profile_name.as_str()) {
                    if let Some(k) = prof["wpa2-pre-shared-key"]
                        .as_str()
                        .or_else(|| prof["wpa-pre-shared-key"].as_str())
                    {
                        if !k.is_empty() {
                            wifi_pass = k.to_string();
                        }
                    }
                }
            }
        }
    }

    Ok(json!({
        "success": true,
        "ssid": ssid,
        "password": wifi_pass,
        "security": "WPA2-PSK",
        "gateway_ip": host,
        "note": "تم الجلب من إعدادات MikroTik Wireless"
    }))
}

fn parse_mikrotik_limit_kbps(max_limit: &str) -> (u32, u32) {
    // الصيغة في MikroTik: "upload/download" بالبت في الثانية
    let mut parts = max_limit.split('/');
    let up_raw = parts.next().unwrap_or("0").trim();
    let down_raw = parts.next().unwrap_or("0").trim();

    let parse_one = |s: &str| -> u32 {
        if let Some(k) = s.strip_suffix('k').or_else(|| s.strip_suffix('K')) {
            k.parse::<u32>().unwrap_or(0)
        } else if let Some(m) = s.strip_suffix('M').or_else(|| s.strip_suffix('m')) {
            m.parse::<u32>().unwrap_or(0) * 1024
        } else {
            s.parse::<u64>().map(|bps| (bps / 1000) as u32).unwrap_or(0)
        }
    };

    (parse_one(down_raw), parse_one(up_raw))
}

async fn mikrotik_list_devices(host: &str, user: &str, pass: &str) -> Result<Value, String> {
    let client = build_http_client(8)?;
    let base = mikrotik_base_url(&client, host, user, pass).await?;

    // 1. جلب الأجهزة المحظورة من جدار الحماية
    let mut blocked_macs: HashSet<String> = HashSet::new();
    if let Ok(fw_resp) = client
        .get(format!("{}/ip/firewall/filter", base))
        .basic_auth(user, Some(pass))
        .send()
        .await
    {
        if let Ok(rules) = fw_resp.json::<Vec<Value>>().await {
            for r in rules {
                if r["comment"].as_str() == Some("NetManagerBlock")
                    && r["disabled"].as_str() != Some("true")
                {
                    if let Some(mac) = r["src-mac-address"].as_str() {
                        blocked_macs.insert(mac.to_uppercase());
                    }
                }
            }
        }
    }

    // 2. جلب قواعد تحديد السرعة (Simple Queues)
    let mut speed_limits: HashMap<String, (u32, u32)> = HashMap::new();
    if let Ok(q_resp) = client
        .get(format!("{}/queue/simple", base))
        .basic_auth(user, Some(pass))
        .send()
        .await
    {
        if let Ok(queues) = q_resp.json::<Vec<Value>>().await {
            for q in queues {
                if let Some(name) = q["name"].as_str() {
                    if let Some(ip) = name.strip_prefix("netmgr_") {
                        let max_lim = q["max-limit"].as_str().unwrap_or("0/0");
                        speed_limits.insert(ip.to_string(), parse_mikrotik_limit_kbps(max_lim));
                    }
                }
            }
        }
    }

    // 3. جلب عقود DHCP للأجهزة المتصلة
    let leases: Vec<Value> = client
        .get(format!("{}/ip/dhcp-server/lease", base))
        .basic_auth(user, Some(pass))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let mut devices = Vec::new();
    for l in leases {
        let ip = l["address"].as_str().unwrap_or("").to_string();
        if ip.is_empty() {
            continue;
        }
        let mac = l["mac-address"].as_str().unwrap_or("00:00:00:00:00:00").to_uppercase();
        let hostname = l["host-name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("جهاز متصل")
            .to_string();

        let is_blocked = blocked_macs.contains(&mac);
        let (down_kbps, up_kbps) = speed_limits.get(&ip).copied().unwrap_or((0, 0));

        devices.push(DeviceItem {
            ip,
            mac,
            hostname,
            is_blocked,
            download_limit_kbps: down_kbps,
            upload_limit_kbps: up_kbps,
            status_text: format_status(is_blocked, down_kbps, up_kbps),
        });
    }

    Ok(json!({
        "success": true,
        "message": format!("تم جلب {} جهاز من راوتر MikroTik", devices.len()),
        "devices": devices
    }))
}

async fn mikrotik_toggle_block(
    host: &str,
    user: &str,
    pass: &str,
    mac: &str,
    block: bool,
) -> Result<Value, String> {
    let client = build_http_client(8)?;
    let base = mikrotik_base_url(&client, host, user, pass).await?;
    let target_mac = mac.trim().to_uppercase();

    // إزالة أي قواعد سابقة لهذا العنوان لتجنب التكرار
    if let Ok(fw_resp) = client
        .get(format!("{}/ip/firewall/filter", base))
        .basic_auth(user, Some(pass))
        .send()
        .await
    {
        if let Ok(rules) = fw_resp.json::<Vec<Value>>().await {
            for r in rules {
                let rule_mac = r["src-mac-address"].as_str().unwrap_or("").to_uppercase();
                if r["comment"].as_str() == Some("NetManagerBlock") && rule_mac == target_mac {
                    if let Some(id) = r[".id"].as_str() {
                        let _ = client
                            .delete(format!("{}/ip/firewall/filter/{}", base, id))
                            .basic_auth(user, Some(pass))
                            .send()
                            .await;
                    }
                }
            }
        }
    }

    if block {
        let payload = json!({
            "chain": "forward",
            "src-mac-address": target_mac,
            "action": "drop",
            "comment": "NetManagerBlock"
        });
        let resp = client
            .put(format!("{}/ip/firewall/filter", base))
            .basic_auth(user, Some(pass))
            .json(&payload)
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
            return Err(format!("رفض الراوتر إضافة قاعدة الحظر: {}", resp.status()));
        }
        Ok(json!({
            "success": true,
            "message": format!("تم فصل الإنترنت عن الجهاز ({}) بنجاح", target_mac)
        }))
    } else {
        Ok(json!({
            "success": true,
            "message": format!("تم إلغاء حظر الجهاز ({}) وإعادة الإنترنت", target_mac)
        }))
    }
}

async fn mikrotik_set_speed(
    host: &str,
    user: &str,
    pass: &str,
    ip: &str,
    down_kbps: u32,
    up_kbps: u32,
) -> Result<Value, String> {
    let client = build_http_client(8)?;
    let base = mikrotik_base_url(&client, host, user, pass).await?;
    let queue_name = format!("netmgr_{}", ip.trim());

    // حذف القاعدة القديمة إن وجدت
    if let Ok(q_resp) = client
        .get(format!("{}/queue/simple", base))
        .basic_auth(user, Some(pass))
        .send()
        .await
    {
        if let Ok(queues) = q_resp.json::<Vec<Value>>().await {
            for q in queues {
                if q["name"].as_str() == Some(queue_name.as_str()) {
                    if let Some(id) = q[".id"].as_str() {
                        let _ = client
                            .delete(format!("{}/queue/simple/{}", base, id))
                            .basic_auth(user, Some(pass))
                            .send()
                            .await;
                    }
                }
            }
        }
    }

    if down_kbps > 0 || up_kbps > 0 {
        let safe_down = down_kbps.max(64);
        let safe_up = up_kbps.max(64);
        let payload = json!({
            "name": queue_name,
            "target": format!("{}/32", ip.trim()),
            "max-limit": format!("{}k/{}k", safe_up, safe_down),
            "comment": "NetManagerQoS"
        });
        let resp = client
            .put(format!("{}/queue/simple", base))
            .basic_auth(user, Some(pass))
            .json(&payload)
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
            return Err(format!("تعذر تطبيق تحديد السرعة على الراوتر: {}", resp.status()));
        }
        Ok(json!({
            "success": true,
            "message": format!("تم تحديد سرعة {} إلى {}↓ / {}↑ Kbps", ip, safe_down, safe_up)
        }))
    } else {
        Ok(json!({
            "success": true,
            "message": format!("تم إلغاء تحديد السرعة عن {} وإعادة السرعة الكاملة", ip)
        }))
    }
}

// ============================================================================
// OpenWrt ubus JSON-RPC Helpers
// ============================================================================

async fn ubus_call(
    client: &Client,
    host: &str,
    session: &str,
    object: &str,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    let url = format!("http://{}/ubus", host);
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "call",
        "params": [session, object, method, params]
    });

    let resp: Value = client
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("تعذر الاتصال بواجهة OpenWrt ubus: {}", e))?
        .json()
        .await
        .map_err(|e| format!("استجابة غير صالحة من OpenWrt: {}", e))?;

    if let Some(err) = resp.get("error") {
        return Err(format!("خطأ صلاحيات ubus: {}", err));
    }

    let result = resp
        .get("result")
        .and_then(|r| r.as_array())
        .ok_or_else(|| "حقل result غير موجود في استجابة ubus".to_string())?;

    let code = result.first().and_then(|c| c.as_i64()).unwrap_or(-1);
    if code != 0 {
        return Err(format!("رفض نظام OpenWrt العملية (رمز الحالة {})", code));
    }

    Ok(result.get(1).cloned().unwrap_or(json!({})))
}

async fn openwrt_login(client: &Client, host: &str, user: &str, pass: &str) -> Result<String, String> {
    let data = ubus_call(
        client,
        host,
        "00000000000000000000000000000000",
        "session",
        "login",
        json!({
            "username": user,
            "password": pass
        }),
    )
    .await?;

    data["ubus_rpc_session"]
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "فشل تسجيل الدخول إلى OpenWrt: تحقق من اسم المستخدم وكلمة المرور".to_string())
}

async fn openwrt_connect(host: &str, user: &str, pass: &str) -> Result<Value, String> {
    let client = build_http_client(7)?;
    let session = openwrt_login(&client, host, user, pass).await?;
    let board = ubus_call(&client, host, &session, "system", "board", json!({}))
        .await
        .unwrap_or_else(|_| json!({}));
    let model = board["model"].as_str().unwrap_or("OpenWrt Router");
    Ok(json!({
        "success": true,
        "message": format!("متصل بنجاح براوتر {}", model),
        "router_model": model
    }))
}

async fn openwrt_wifi_details(
    host: &str,
    user: &str,
    pass: &str,
    local_ssid: &str,
) -> Result<Value, String> {
    let client = build_http_client(7)?;
    let session = openwrt_login(&client, host, user, pass).await?;
    let data = ubus_call(
        &client,
        host,
        &session,
        "uci",
        "get",
        json!({ "config": "wireless" }),
    )
    .await?;

    let mut ssid = if local_ssid.is_empty() {
        "OpenWrt".to_string()
    } else {
        local_ssid.to_string()
    };
    let mut key = "شبكة مفتوحة أو غير متاح".to_string();
    let mut enc = "WPA2-PSK".to_string();

    if let Some(values) = data["values"].as_object() {
        for (_sec_name, sec_val) in values {
            if sec_val[".type"].as_str() == Some("wifi-iface") {
                if let Some(s) = sec_val["ssid"].as_str() {
                    ssid = s.to_string();
                }
                if let Some(k) = sec_val["key"].as_str() {
                    if !k.is_empty() {
                        key = k.to_string();
                    }
                }
                if let Some(e) = sec_val["encryption"].as_str() {
                    enc = e.to_uppercase();
                }
                break;
            }
        }
    }

    Ok(json!({
        "success": true,
        "ssid": ssid,
        "password": key,
        "security": enc,
        "gateway_ip": host,
        "note": "تم الجلب من إعدادات OpenWrt UCI"
    }))
}

async fn openwrt_list_devices(host: &str, user: &str, pass: &str) -> Result<Value, String> {
    let client = build_http_client(8)?;
    let session = openwrt_login(&client, host, user, pass).await?;

    let mut blocked_macs: HashSet<String> = HashSet::new();
    if let Ok(fw) = ubus_call(
        &client,
        host,
        &session,
        "uci",
        "get",
        json!({ "config": "firewall" }),
    )
    .await
    {
        if let Some(values) = fw["values"].as_object() {
            for (_k, v) in values {
                if v["name"].as_str() == Some("NetManagerBlock") {
                    if let Some(m) = v["src_mac"].as_str() {
                        blocked_macs.insert(m.to_uppercase());
                    }
                }
            }
        }
    }

    let mut devices = Vec::new();

    // المحاولة الأولى: luci-rpc getDHCPLeases
    if let Ok(leases_obj) = ubus_call(
        &client,
        host,
        &session,
        "luci-rpc",
        "getDHCPLeases",
        json!({}),
    )
    .await
    {
        if let Some(arr) = leases_obj["dhcp_leases"].as_array() {
            for item in arr {
                let ip = item["ipaddr"].as_str().unwrap_or("").to_string();
                if ip.is_empty() {
                    continue;
                }
                let mac = item["macaddr"].as_str().unwrap_or("").to_uppercase();
                let hostname = item["hostname"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("جهاز متصل")
                    .to_string();
                let is_blocked = blocked_macs.contains(&mac);
                devices.push(DeviceItem {
                    ip,
                    mac,
                    hostname,
                    is_blocked,
                    download_limit_kbps: 0,
                    upload_limit_kbps: 0,
                    status_text: format_status(is_blocked, 0, 0),
                });
            }
        }
    }

    // المحاولة الاحتياطية: قراءة /tmp/dhcp.leases عبر ubus file.read
    if devices.is_empty() {
        if let Ok(file_obj) = ubus_call(
            &client,
            host,
            &session,
            "file",
            "read",
            json!({ "path": "/tmp/dhcp.leases" }),
        )
        .await
        {
            if let Some(content) = file_obj["data"].as_str() {
                for line in content.lines() {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 4 {
                        let mac = parts[1].to_uppercase();
                        let ip = parts[2].to_string();
                        let hostname = if parts[3] == "*" {
                            "جهاز متصل".to_string()
                        } else {
                            parts[3].to_string()
                        };
                        let is_blocked = blocked_macs.contains(&mac);
                        devices.push(DeviceItem {
                            ip,
                            mac,
                            hostname,
                            is_blocked,
                            download_limit_kbps: 0,
                            upload_limit_kbps: 0,
                            status_text: format_status(is_blocked, 0, 0),
                        });
                    }
                }
            }
        }
    }

    Ok(json!({
        "success": true,
        "message": format!("تم العثور على {} جهاز عبر OpenWrt", devices.len()),
        "devices": devices
    }))
}

async fn openwrt_toggle_block(
    host: &str,
    user: &str,
    pass: &str,
    mac: &str,
    block: bool,
) -> Result<Value, String> {
    let client = build_http_client(8)?;
    let session = openwrt_login(&client, host, user, pass).await?;
    let target_mac = mac.trim().to_uppercase();

    // إزالة القواعد المطابقة السابقة
    if let Ok(fw) = ubus_call(
        &client,
        host,
        &session,
        "uci",
        "get",
        json!({ "config": "firewall" }),
    )
    .await
    {
        if let Some(values) = fw["values"].as_object() {
            for (sec_name, v) in values {
                let r_mac = v["src_mac"].as_str().unwrap_or("").to_uppercase();
                if v["name"].as_str() == Some("NetManagerBlock") && r_mac == target_mac {
                    let _ = ubus_call(
                        &client,
                        host,
                        &session,
                        "uci",
                        "delete",
                        json!({ "config": "firewall", "section": sec_name }),
                    )
                    .await;
                }
            }
        }
    }

    if block {
        let added = ubus_call(
            &client,
            host,
            &session,
            "uci",
            "add",
            json!({
                "config": "firewall",
                "type": "rule",
                "values": {
                    "name": "NetManagerBlock",
                    "src": "lan",
                    "dest": "wan",
                    "src_mac": target_mac,
                    "target": "REJECT"
                }
            }),
        )
        .await?;
        let _ = added;
    }

    let _ = ubus_call(
        &client,
        host,
        &session,
        "uci",
        "commit",
        json!({ "config": "firewall" }),
    )
    .await?;

    let _ = ubus_call(
        &client,
        host,
        &session,
        "file",
        "exec",
        json!({ "command": "/etc/init.d/firewall", "params": ["reload"] }),
    )
    .await;

    Ok(json!({
        "success": true,
        "message": if block {
            format!("تم حظر الجهاز {} في جدار حماية OpenWrt", target_mac)
        } else {
            format!("تم إلغاء حظر الجهاز {} في OpenWrt", target_mac)
        }
    }))
}

async fn openwrt_set_speed(
    host: &str,
    user: &str,
    pass: &str,
    ip: &str,
    down_kbps: u32,
    up_kbps: u32,
) -> Result<Value, String> {
    let client = build_http_client(8)?;
    let session = openwrt_login(&client, host, user, pass).await?;
    let clean_ip: String = ip
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.')
        .collect();

    if clean_ip.is_empty() {
        return Err("عنوان IP غير صالح".to_string());
    }

    let script = if down_kbps > 0 || up_kbps > 0 {
        let d = down_kbps.max(64);
        let u = up_kbps.max(64);
        format!(
            "nft add table inet netmgr 2>/dev/null; \
             nft add chain inet netmgr forward '{{ type filter hook forward priority 0; }}' 2>/dev/null; \
             nft flush chain inet netmgr forward 2>/dev/null; \
             nft add rule inet netmgr forward ip daddr {} limit rate over {} kbytes/second drop; \
             nft add rule inet netmgr forward ip saddr {} limit rate over {} kbytes/second drop",
            clean_ip,
            (d / 8).max(8),
            clean_ip,
            (u / 8).max(8)
        )
    } else {
        "nft flush chain inet netmgr forward 2>/dev/null || true".to_string()
    };

    ubus_call(
        &client,
        host,
        &session,
        "file",
        "exec",
        json!({
            "command": "/bin/sh",
            "params": ["-c", script]
        }),
    )
    .await?;

    Ok(json!({
        "success": true,
        "message": if down_kbps > 0 || up_kbps > 0 {
            format!("تم تطبيق تحديد السرعة على {} في OpenWrt", clean_ip)
        } else {
            format!("تمت إزالة تحديد السرعة في OpenWrt للجهاز {}", clean_ip)
        }
    }))
}

// ============================================================================
// Pure-Rust Async LAN Scanner (Works on any Wi-Fi Router without Root)
// ============================================================================

async fn probe_port(ip: &str, port: u16) -> bool {
    if let Ok(addr) = format!("{}:{}", ip, port).parse::<SocketAddr>() {
        match tokio::time::timeout(Duration::from_millis(280), TcpStream::connect(addr)).await {
            Ok(Ok(_)) => true,
            Ok(Err(e)) => e.kind() == std::io::ErrorKind::ConnectionRefused,
            Err(_) => false,
        }
    } else {
        false
    }
}

async fn is_host_alive(ip: &str) -> bool {
    let (p80, p443, p62078, p53) = tokio::join!(
        probe_port(ip, 80),
        probe_port(ip, 443),
        probe_port(ip, 62078),
        probe_port(ip, 53)
    );
    p80 || p443 || p62078 || p53
}

async fn scan_local_subnet(gateway_host: &str) -> Result<Value, String> {
    let parts: Vec<&str> = gateway_host.split('.').collect();
    let prefix = if parts.len() == 4 {
        format!("{}.{}.{}.", parts[0], parts[1], parts[2])
    } else {
        "192.168.1.".to_string()
    };

    let semaphore = Arc::new(Semaphore::new(64));
    let mut handles = Vec::with_capacity(254);

    for host_num in 1..=254u16 {
        let ip = format!("{}{}", prefix, host_num);
        let sem = Arc::clone(&semaphore);
        let gw = gateway_host.to_string();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await.ok()?;
            if ip == gw || is_host_alive(&ip).await {
                Some(ip)
            } else {
                None
            }
        }));
    }

    let mut devices = Vec::new();
    for h in handles {
        if let Ok(Some(ip)) = h.await {
            let is_gw = ip == gateway_host;
            devices.push(DeviceItem {
                ip: ip.clone(),
                mac: "محجوب بواسطة أمان أندرويد 10+".to_string(),
                hostname: if is_gw {
                    "بوابة الراوتر الرئيسية (Gateway)".to_string()
                } else {
                    format!("جهاز نشط ({})", ip)
                },
                is_blocked: false,
                download_limit_kbps: 0,
                upload_limit_kbps: 0,
                status_text: if is_gw {
                    "الراوتر المتصل".to_string()
                } else {
                    "متصل بالشبكة المحلية".to_string()
                },
            });
        }
    }

    Ok(json!({
        "success": true,
        "message": format!("اكتشف فاحص Rust عدد {} أجهزة نشطة على الشبكة", devices.len()),
        "devices": devices
    }))
}

// ============================================================================
// JNI Exports for Android (com.netmanager.app.RustBridge)
// ============================================================================

#[no_mangle]
pub extern "system" fn Java_com_netmanager_app_RustBridge_connectRouter<'local>(
    mut env: JNIEnv<'local>,
    _thiz: JObject<'local>,
    router_type: JString<'local>,
    gateway_ip: JString<'local>,
    username: JString<'local>,
    password: JString<'local>,
) -> jstring {
    let r_type = jstr_to_string(&mut env, &router_type);
    let host = normalize_gateway_host(&jstr_to_string(&mut env, &gateway_ip));
    let user = jstr_to_string(&mut env, &username);
    let pass = jstr_to_string(&mut env, &password);

    let response = match r_type.as_str() {
        "demo" => json!({
            "success": true,
            "message": "تم تفعيل وضع المحاكاة التجريبي بنواة Rust بنجاح",
            "router_model": "محاكي راوتر افتراضي (Rust Core)"
        }),
        "lan_scan" => json!({
            "success": true,
            "message": format!("جاهز لفحص الأجهزة النشطة على الشبكة {}", host),
            "router_model": "فاحص الشبكة المحلية العام (TCP Async Scanner)"
        }),
        "mikrotik" => match runtime() {
            Ok(rt) => rt
                .block_on(mikrotik_connect(&host, &user, &pass))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        "openwrt" => match runtime() {
            Ok(rt) => rt
                .block_on(openwrt_connect(&host, &user, &pass))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        _ => json!({ "success": false, "message": "نوع الراوتر غير معروف" }),
    };

    value_to_jstring(&mut env, &response)
}

#[no_mangle]
pub extern "system" fn Java_com_netmanager_app_RustBridge_getWifiDetails<'local>(
    mut env: JNIEnv<'local>,
    _thiz: JObject<'local>,
    router_type: JString<'local>,
    gateway_ip: JString<'local>,
    username: JString<'local>,
    password: JString<'local>,
    local_ssid: JString<'local>,
) -> jstring {
    let r_type = jstr_to_string(&mut env, &router_type);
    let host = normalize_gateway_host(&jstr_to_string(&mut env, &gateway_ip));
    let user = jstr_to_string(&mut env, &username);
    let pass = jstr_to_string(&mut env, &password);
    let ssid_hint = jstr_to_string(&mut env, &local_ssid);

    let response = match r_type.as_str() {
        "demo" => {
            let demo_pass = demo_state()
                .lock()
                .map(|s| s.wifi_password.clone())
                .unwrap_or_else(|_| "HomeFiber@2026".to_string());
            let display_ssid = if ssid_hint.is_empty() || ssid_hint.contains("unknown") {
                "Home_Fiber_5G".to_string()
            } else {
                ssid_hint
            };
            json!({
                "success": true,
                "ssid": display_ssid,
                "password": demo_pass,
                "security": "WPA2/WPA3-Personal",
                "gateway_ip": host,
                "note": "بيانات تجريبية من وضع المحاكاة"
            })
        }
        "lan_scan" => {
            let display_ssid = if ssid_hint.is_empty() {
                "الشبكة المتصلة حالياً".to_string()
            } else {
                ssid_hint
            };
            json!({
                "success": true,
                "ssid": display_ssid,
                "password": "يتطلب تسجيل دخول الراوتر (MikroTik/OpenWrt) أو فتح صفحة الراوتر",
                "security": "محمي بنظام أندرويد 10+",
                "gateway_ip": host,
                "note": "استخدم زر فتح صفحة الراوتر لقراءة كلمة المرور في الراوترات التجارية"
            })
        }
        "mikrotik" => match runtime() {
            Ok(rt) => rt
                .block_on(mikrotik_wifi_details(&host, &user, &pass, &ssid_hint))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        "openwrt" => match runtime() {
            Ok(rt) => rt
                .block_on(openwrt_wifi_details(&host, &user, &pass, &ssid_hint))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        _ => json!({ "success": false, "message": "نوع الراوتر غير مدعوم" }),
    };

    value_to_jstring(&mut env, &response)
}

#[no_mangle]
pub extern "system" fn Java_com_netmanager_app_RustBridge_listConnectedDevices<'local>(
    mut env: JNIEnv<'local>,
    _thiz: JObject<'local>,
    router_type: JString<'local>,
    gateway_ip: JString<'local>,
    username: JString<'local>,
    password: JString<'local>,
) -> jstring {
    let r_type = jstr_to_string(&mut env, &router_type);
    let host = normalize_gateway_host(&jstr_to_string(&mut env, &gateway_ip));
    let user = jstr_to_string(&mut env, &username);
    let pass = jstr_to_string(&mut env, &password);

    let response = match r_type.as_str() {
        "demo" => {
            let list = demo_state()
                .lock()
                .map(|s| s.devices.clone())
                .unwrap_or_default();
            json!({
                "success": true,
                "message": format!("وضع المحاكاة: {} أجهزة متصلة", list.len()),
                "devices": list
            })
        }
        "lan_scan" => match runtime() {
            Ok(rt) => rt
                .block_on(scan_local_subnet(&host))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        "mikrotik" => match runtime() {
            Ok(rt) => rt
                .block_on(mikrotik_list_devices(&host, &user, &pass))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        "openwrt" => match runtime() {
            Ok(rt) => rt
                .block_on(openwrt_list_devices(&host, &user, &pass))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        _ => json!({ "success": false, "message": "نوع الراوتر غير مدعوم" }),
    };

    value_to_jstring(&mut env, &response)
}

#[no_mangle]
pub extern "system" fn Java_com_netmanager_app_RustBridge_toggleBlockDevice<'local>(
    mut env: JNIEnv<'local>,
    _thiz: JObject<'local>,
    router_type: JString<'local>,
    gateway_ip: JString<'local>,
    username: JString<'local>,
    password: JString<'local>,
    mac_address: JString<'local>,
    ip_address: JString<'local>,
    block: jboolean,
) -> jstring {
    let r_type = jstr_to_string(&mut env, &router_type);
    let host = normalize_gateway_host(&jstr_to_string(&mut env, &gateway_ip));
    let user = jstr_to_string(&mut env, &username);
    let pass = jstr_to_string(&mut env, &password);
    let mac = jstr_to_string(&mut env, &mac_address);
    let ip = jstr_to_string(&mut env, &ip_address);
    let should_block = block != 0;

    let response = match r_type.as_str() {
        "demo" => {
            if let Ok(mut st) = demo_state().lock() {
                for dev in st.devices.iter_mut() {
                    if dev.ip == ip || dev.mac.eq_ignore_ascii_case(&mac) {
                        dev.is_blocked = should_block;
                        dev.status_text = format_status(
                            dev.is_blocked,
                            dev.download_limit_kbps,
                            dev.upload_limit_kbps,
                        );
                    }
                }
            }
            json!({
                "success": true,
                "message": if should_block {
                    format!("(محاكاة) تم فصل الإنترنت عن الجهاز {}", ip)
                } else {
                    format!("(محاكاة) تمت إعادة الإنترنت للجهاز {}", ip)
                }
            })
        }
        "lan_scan" => json!({
            "success": false,
            "message": "فصل الأجهزة يتطلب صلاحيات الراوتر: اختر MikroTik أو OpenWrt أو افتح لوحة تحكم الراوتر"
        }),
        "mikrotik" => match runtime() {
            Ok(rt) => rt
                .block_on(mikrotik_toggle_block(&host, &user, &pass, &mac, should_block))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        "openwrt" => match runtime() {
            Ok(rt) => rt
                .block_on(openwrt_toggle_block(&host, &user, &pass, &mac, should_block))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        _ => json!({ "success": false, "message": "نوع الراوتر غير مدعوم" }),
    };

    value_to_jstring(&mut env, &response)
}

#[no_mangle]
pub extern "system" fn Java_com_netmanager_app_RustBridge_setDeviceSpeedLimit<'local>(
    mut env: JNIEnv<'local>,
    _thiz: JObject<'local>,
    router_type: JString<'local>,
    gateway_ip: JString<'local>,
    username: JString<'local>,
    password: JString<'local>,
    ip_address: JString<'local>,
    mac_address: JString<'local>,
    download_kbps: jint,
    upload_kbps: jint,
) -> jstring {
    let r_type = jstr_to_string(&mut env, &router_type);
    let host = normalize_gateway_host(&jstr_to_string(&mut env, &gateway_ip));
    let user = jstr_to_string(&mut env, &username);
    let pass = jstr_to_string(&mut env, &password);
    let ip = jstr_to_string(&mut env, &ip_address);
    let mac = jstr_to_string(&mut env, &mac_address);
    let down = if download_kbps < 0 { 0 } else { download_kbps as u32 };
    let up = if upload_kbps < 0 { 0 } else { upload_kbps as u32 };

    let response = match r_type.as_str() {
        "demo" => {
            if let Ok(mut st) = demo_state().lock() {
                for dev in st.devices.iter_mut() {
                    if dev.ip == ip || dev.mac.eq_ignore_ascii_case(&mac) {
                        dev.download_limit_kbps = down;
                        dev.upload_limit_kbps = up;
                        dev.status_text = format_status(dev.is_blocked, down, up);
                    }
                }
            }
            json!({
                "success": true,
                "message": if down > 0 || up > 0 {
                    format!("(محاكاة) تم تبطيء سرعة {} إلى {}↓ / {}↑ Kbps", ip, down, up)
                } else {
                    format!("(محاكاة) تمت استعادة السرعة الكاملة للجهاز {}", ip)
                }
            })
        }
        "lan_scan" => json!({
            "success": false,
            "message": "تحديد السرعة (QoS) يتم عبر إعدادات الراوتر: اختر MikroTik أو OpenWrt أو افتح صفحة الراوتر"
        }),
        "mikrotik" => match runtime() {
            Ok(rt) => rt
                .block_on(mikrotik_set_speed(&host, &user, &pass, &ip, down, up))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        "openwrt" => match runtime() {
            Ok(rt) => rt
                .block_on(openwrt_set_speed(&host, &user, &pass, &ip, down, up))
                .unwrap_or_else(|e| json!({ "success": false, "message": e })),
            Err(e) => json!({ "success": false, "message": e }),
        },
        _ => json!({ "success": false, "message": "نوع الراوتر غير مدعوم" }),
    };

    value_to_jstring(&mut env, &response)
}
