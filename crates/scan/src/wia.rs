use crate::{to_jpeg, ScanError, ScanOptions, Scanner, ScannerInfo};
use serde::Deserialize;

/// PowerShell prints one object as a bare object and several as an array, so
/// the script always wraps in @(...). The parser still accepts both.
pub fn list_script() -> &'static str {
    r#"
$ErrorActionPreference = 'Stop'
try {
  $dm = New-Object -ComObject WIA.DeviceManager
  $out = @()
  foreach ($d in $dm.DeviceInfos) {
    if ($d.Type -eq 1) {
      $out += [pscustomobject]@{ id = [string]$d.DeviceID; name = [string]$d.Properties.Item('Name').Value }
    }
  }
  ConvertTo-Json -InputObject @{ ok = $true; devices = @($out) } -Compress -Depth 4
} catch {
  ConvertTo-Json -InputObject @{ ok = $false; message = $_.Exception.Message } -Compress
}
"#
}

/// Placeholders: __DEVICE__ (empty = first scanner), __DPI__, __INTENT__ (1 colour, 2 grey), __OUT__.
pub fn scan_script(device_id: Option<&str>, opts: &ScanOptions, out_path: &str) -> String {
    let esc = |s: &str| s.replace('\'', "''");
    r#"
$ErrorActionPreference = 'Stop'
try {
  $dm = New-Object -ComObject WIA.DeviceManager
  $want = '__DEVICE__'
  $info = $null
  foreach ($d in $dm.DeviceInfos) {
    if ($d.Type -ne 1) { continue }
    if ($want -eq '' -or $d.DeviceID -eq $want) { $info = $d; break }
  }
  if ($info -eq $null) { throw 'NO_SCANNER' }
  $dev = $info.Connect()
  $item = $dev.Items.Item(1)
  function SetProp($it, $id, $val) { try { $it.Properties.Item($id).Value = $val } catch {} }
  SetProp $item 6146 __INTENT__   # current intent
  SetProp $item 6147 __DPI__      # horizontal resolution
  SetProp $item 6148 __DPI__      # vertical resolution
  $img = $item.Transfer('{B96B3CAE-0728-11D3-9D7B-0000F81EF32E}')
  $path = '__OUT__'
  if (Test-Path $path) { Remove-Item $path -Force }
  $img.SaveFile($path)
  ConvertTo-Json -InputObject @{ ok = $true; path = $path } -Compress
} catch {
  ConvertTo-Json -InputObject @{ ok = $false; message = $_.Exception.Message } -Compress
}
"#
    .replace("__DEVICE__", &esc(device_id.unwrap_or("")))
    .replace("__INTENT__", if opts.color { "1" } else { "2" })
    .replace("__DPI__", &opts.dpi.to_string())
    .replace("__OUT__", &esc(out_path))
}

#[derive(Deserialize)]
struct ListReply {
    ok: bool,
    #[serde(default)]
    message: String,
    #[serde(default)]
    devices: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct ScanReply {
    ok: bool,
    #[serde(default)]
    message: String,
    #[serde(default)]
    path: String,
}

fn last_json_line(out: &str) -> &str {
    out.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or("").trim()
}

pub fn parse_devices(output: &str) -> Result<Vec<ScannerInfo>, ScanError> {
    let line = last_json_line(output);
    let r: ListReply = serde_json::from_str(line).map_err(|_| ScanError::Other(format!("Unreadable answer from the scanner service: {}", output.trim())))?;
    if !r.ok {
        return Err(map_wia_error(&r.message));
    }
    let v = r.devices.unwrap_or(serde_json::Value::Null);
    let items: Vec<serde_json::Value> = match v {
        serde_json::Value::Array(a) => a,
        serde_json::Value::Null => vec![],
        obj => vec![obj],
    };
    Ok(items
        .into_iter()
        .filter_map(|d| Some(ScannerInfo { id: d.get("id")?.as_str()?.to_string(), name: d.get("name")?.as_str()?.to_string() }))
        .collect())
}

/// Returns the path of the saved image.
pub fn parse_scan_result(output: &str) -> Result<String, ScanError> {
    let line = last_json_line(output);
    let r: ScanReply = serde_json::from_str(line).map_err(|_| ScanError::Other(format!("Unreadable answer from the scanner service: {}", output.trim())))?;
    if r.ok && !r.path.is_empty() {
        Ok(r.path)
    } else {
        Err(map_wia_error(&r.message))
    }
}

/// Maps WIA / COM messages to errors the operator can act on.
pub fn map_wia_error(message: &str) -> ScanError {
    let m = message.to_ascii_uppercase();
    if m.contains("NO_SCANNER") || m.contains("0X80210015") {
        ScanError::NoScanner
    } else if m.contains("0X80210005") || m.contains("0X80210001") && m.contains("OFFLINE") {
        ScanError::Offline
    } else if m.contains("0X80210006") {
        ScanError::Busy
    } else if m.contains("0X80210017") || m.contains("0X80210007") || m.contains("0X80210009") || m.contains("0X8021000A") {
        ScanError::Device(message.trim().to_string())
    } else if m.is_empty() {
        ScanError::Other("The scanner gave no details".into())
    } else {
        ScanError::Other(message.trim().to_string())
    }
}

pub struct WiaScanner;

impl WiaScanner {
    pub fn new() -> WiaScanner {
        WiaScanner
    }

    #[cfg(windows)]
    fn run(script: &str) -> Result<String, ScanError> {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let dir = std::env::temp_dir();
        let file = dir.join(format!("regscan-{}-{}.ps1", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
        // UTF-8 with BOM so Windows PowerShell 5 reads it correctly
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(script.as_bytes());
        std::fs::write(&file, bytes).map_err(|e| ScanError::Other(e.to_string()))?;
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&file)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = std::fs::remove_file(&file);
        let out = out.map_err(|e| ScanError::Other(format!("PowerShell could not be started: {e}")))?;
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }

    #[cfg(not(windows))]
    fn run(_script: &str) -> Result<String, ScanError> {
        Err(ScanError::Unsupported)
    }
}

impl Default for WiaScanner {
    fn default() -> Self {
        Self::new()
    }
}

impl Scanner for WiaScanner {
    fn devices(&self) -> Result<Vec<ScannerInfo>, ScanError> {
        parse_devices(&Self::run(list_script())?)
    }

    fn scan(&self, device_id: Option<&str>, opts: &ScanOptions) -> Result<Vec<u8>, ScanError> {
        let tmp = std::env::temp_dir().join(format!("regscan-scan-{}.jpg", std::process::id()));
        let path = tmp.to_string_lossy().to_string();
        let out = Self::run(&scan_script(device_id, opts, &path))?;
        let saved = parse_scan_result(&out)?;
        let bytes = std::fs::read(&saved).map_err(|e| ScanError::Other(e.to_string()))?;
        let _ = std::fs::remove_file(&saved);
        to_jpeg(&bytes, opts.jpeg_quality)
    }
}
