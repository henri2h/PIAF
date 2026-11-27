//! The name this session shows in session lists ("PIAF on Pixel 10a"),
//! here and in other clients.

/// The name sessions signed in before got: renamed on start.
const LEGACY_NAME: &str = "persist-session client";

/// "PIAF on <device>": the phone's model on Android, the computer's host
/// name (else the OS) on desktop.
pub fn device_name() -> String {
    format_name(device().as_deref())
}

fn format_name(device: Option<&str>) -> String {
    match device.map(str::trim).filter(|d| !d.is_empty()) {
        Some(device) => format!("PIAF on {device}"),
        None => "PIAF".to_string(),
    }
}

#[cfg(target_os = "android")]
fn device() -> Option<String> {
    // `ro.product.model` reads well on current phones ("Pixel 10a",
    // "Fairphone 6").
    let out = std::process::Command::new("getprop")
        .arg("ro.product.model")
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(not(target_os = "android"))]
fn device() -> Option<String> {
    let host = std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty());
    let os = match std::env::consts::OS {
        "linux" => "Linux",
        "macos" => "macOS",
        "windows" => "Windows",
        other => other,
    };
    Some(match host {
        Some(host) => format!("{os} ({host})"),
        None => os.to_string(),
    })
}

/// Renames this session if it still has the old placeholder name. Run on
/// tokio once the client is up; failures only log.
pub async fn rename_legacy(client: matrix_sdk::Client) {
    let Some(device_id) = client.device_id().map(ToOwned::to_owned) else {
        return;
    };
    let Ok(Some(device)) = client.encryption().get_own_device().await else {
        return;
    };
    if device.display_name() != Some(LEGACY_NAME) {
        return;
    }
    if let Err(e) = client.rename_device(&device_id, &device_name()).await {
        tracing::debug!("renaming this session failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::format_name;

    #[test]
    fn names_the_session_after_the_device() {
        assert_eq!(format_name(Some("Pixel 10a")), "PIAF on Pixel 10a");
        assert_eq!(format_name(Some("  ")), "PIAF");
        assert_eq!(format_name(None), "PIAF");
    }
}
