use std::time::Duration;

/// Builds an HTTPS-capable `ureq::Agent` for the current platform:
/// - Windows: explicitly attaches `native_tls::TlsConnector` (OS SChannel, zero OpenSSL DLLs).
///   Note: `ureq 2.x` never auto-wires `native-tls` into `ureq::get()`, so all HTTPS calls
///   MUST go through this builder.
/// - Linux: uses `ureq`'s built-in `rustls` (`tls` feature).
pub fn build_agent() -> Result<ureq::Agent, String> {
    let builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60));

    #[cfg(target_os = "windows")]
    {
        let tls = native_tls::TlsConnector::new()
            .map_err(|e| format!("Windows TLS (SChannel) の初期化に失敗しました: {e}"))?;
        Ok(builder.tls_connector(std::sync::Arc::new(tls)).build())
    }

    #[cfg(not(target_os = "windows"))]
    {
        Ok(builder.build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_tls_enabled_http_agent() {
        assert!(build_agent().is_ok());
    }
}
