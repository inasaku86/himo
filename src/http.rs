use std::sync::{Arc, OnceLock};

static AGENT: OnceLock<ureq::Agent> = OnceLock::new();

/// Shared HTTPS agent for GitHub Releases and Tree-sitter WASM downloads.
///
/// Trusts the OS certificate store (including custom/corporate roots and
/// `SSL_CERT_FILE` / `SSL_CERT_DIR`) and keeps the bundled Mozilla roots so
/// HTTPS still works in minimal images that lack a system CA bundle.
///
/// Proxy handling matches `ureq`'s crate-level helpers: `HTTPS_PROXY` /
/// `HTTP_PROXY` are used only when the `proxy-from-env` feature is enabled.
pub fn agent() -> &'static ureq::Agent {
    AGENT.get_or_init(build_agent)
}

pub fn get(url: &str) -> ureq::Request {
    agent().get(url)
}

fn build_agent() -> ureq::Agent {
    ureq::AgentBuilder::new().tls_config(tls_config()).build()
}

fn tls_config() -> Arc<rustls::ClientConfig> {
    // Match ureq 2.12's rustls backend, which still uses the ring provider.
    // rustls 0.23.48 deprecated ring for lacking post-quantum groups; keep it
    // so release builds stay free of aws-lc C code.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = rustls::ClientConfig::builder_with_provider(provider.into())
        .with_protocol_versions(&[&rustls::version::TLS12, &rustls::version::TLS13])
        .expect("ring provider supports TLS 1.2 and TLS 1.3")
        .with_root_certificates(root_cert_store())
        .with_no_client_auth();
    Arc::new(config)
}

fn root_cert_store() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Ok(native_certs) = rustls_native_certs::load_native_certs() {
        let _ = roots.add_parsable_certificates(native_certs);
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    const TEST_CA_PEM: &str = "-----BEGIN CERTIFICATE-----
MIIDITCCAgmgAwIBAgIUSkwUUzZ/wm/szIUlqxTW/d3Ilg0wDQYJKoZIhvcNAQEL
BQAwIDEeMBwGA1UEAwwVaGltby10ZXN0LWN1c3RvbS1yb290MB4XDTI2MTIyOTA4
MDgwM1oXDTI2MTIzMDA4MDgwM1owIDEeMBwGA1UEAwwVaGltby10ZXN0LWN1c3Rv
bS1yb290MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAmqYxgKPZwMcB
pQCuXRFgsfY0V5s0cM0nKYfwzjnl/5frS6yMfVQV4SB4byZJIWPGK1hiGEgFBAAY
kKZft3hyI6zRYBAbCwKjgV6BQWWwS38CFQMjyUiK6HTaYRNQdBVVHWuAsrBsbLfz
idbo5cu7UnZunSHusQsEEyKKb3JfwiopZsOAdtQNSYi9kX9mWW6N7vrv3f04iiDe
TixsaO2qH8nIRRzGQuonENS1f/9y3FwBF13oNaTbMwonK242tDpu5240DomnxIrc
gDxMM90qiLFikseG/1l7dIeMXUofHZ0ocEjxyqwbmGPKA0FTFT4o2WuXFZGWtUF9
/77SosaAAQIDAQABo1MwUTAdBgNVHQ4EFgQUoMKKaG0S2SwjDm3v+NIwnR7c57Qw
HwYDVR0jBBgwFoAUoMKKaG0S2SwjDm3v+NIwnR7c57QwDwYDVR0TAQH/BAUwAwEB
/zANBgkqhkiG9w0BAQsFAAOCAQEABjUt5d109fc7aaw1QnrlP4AvaQueabnr8a9A
KEbpne40kP5AFBIUJRStnkF3pxaaBl2I2pmNAgVl1W3mbHbvY7wriPQkpfVDVJJv
B6/zQpC+PvBczNaJRgGFC1Ec5YnA00DutqmdNqAFb9KHv5R/VqhCRUYIQ1aXa8S8
jXcJLp7/KpYF11fy13I63G60Q8utEREI5wv6j+37HS0fBiVMn8EibliErUPg/HnE
mhg/flGWwuk8SNeXF+XAtRTaLVtebKRGXoMxDjWobDf42oV+EdJL++RVBWTiwJjX
cioEWhdAE6pS6DBbopAnliKeLb4mI3IvixDsy65vAqC2iPEmwg==
-----END CERTIFICATE-----
";

    #[test]
    fn shared_http_agent_builds_cleanly() {
        let agent = build_agent();
        let _request = agent.get("https://example.invalid/");
        let _cached = super::agent();
        assert!(
            !root_cert_store().is_empty(),
            "root store should include Mozilla fallbacks and/or OS certificates"
        );
    }

    #[test]
    fn ssl_cert_file_loads_custom_root_into_store() {
        let _guard = ENV_LOCK.lock().expect("env lock");
        let dir = tempfile::tempdir().expect("tempdir");
        let pem_path = dir.path().join("custom-root.pem");
        fs::write(&pem_path, TEST_CA_PEM).expect("write test CA");

        let previous_file = std::env::var_os("SSL_CERT_FILE");
        let previous_dir = std::env::var_os("SSL_CERT_DIR");
        std::env::set_var("SSL_CERT_FILE", &pem_path);
        std::env::remove_var("SSL_CERT_DIR");

        let store = root_cert_store();
        let subjects: Vec<Vec<u8>> = store
            .subjects()
            .into_iter()
            .map(|name| name.as_ref().to_vec())
            .collect();

        restore_env("SSL_CERT_FILE", previous_file);
        restore_env("SSL_CERT_DIR", previous_dir);

        assert!(
            subjects
                .iter()
                .any(|subject| contains_cn(subject, b"himo-test-custom-root")),
            "custom SSL_CERT_FILE root should be present in the trust store"
        );
        assert!(
            store.len() > 1,
            "Mozilla webpki-roots fallback should remain alongside the custom root"
        );
    }

    fn restore_env(key: &str, previous: Option<std::ffi::OsString>) {
        match previous {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }

    fn contains_cn(subject: &[u8], cn: &[u8]) -> bool {
        subject.windows(cn.len()).any(|window| window == cn)
    }
}
