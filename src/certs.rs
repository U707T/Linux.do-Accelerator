use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, IsCa, KeyUsagePurpose,
};
use time::{Duration, OffsetDateTime};

use crate::config::AppConfig;
use crate::platform::sync_user_ownership;

#[derive(Debug, Clone)]
pub struct CertificateBundle {
    pub ca_cert_path: PathBuf,
    pub server_cert_path: PathBuf,
    pub server_key_path: PathBuf,
}

const CA_VALIDITY_DAYS: i64 = 365;
const SERVER_VALIDITY_DAYS: i64 = 365;
/// 距离到期不足这么多天就重签，避免用户在使用过程中突然遇到证书过期。
const RENEW_BEFORE_DAYS: i64 = 30;

pub fn ensure_bundle(config: &AppConfig, root: &Path) -> Result<CertificateBundle> {
    generate_bundle(config, root)
}

pub fn load_bundle(root: &Path) -> Result<CertificateBundle> {
    let bundle = bundle_paths(root);
    if !bundle_all_exist(&bundle) {
        bail!(
            "certificate files not found in {}; run setup first",
            root.display()
        );
    }
    Ok(bundle)
}

fn bundle_paths(root: &Path) -> CertificateBundle {
    CertificateBundle {
        ca_cert_path: root.join("linuxdo-accelerator-root-ca.crt"),
        server_cert_path: root.join("linuxdo-accelerator-server.crt"),
        server_key_path: root.join("linuxdo-accelerator-server.key"),
    }
}

fn generate_bundle(config: &AppConfig, root: &Path) -> Result<CertificateBundle> {
    let cert_dir = root.to_path_buf();
    fs::create_dir_all(&cert_dir)
        .with_context(|| format!("failed to create {}", cert_dir.display()))?;

    let bundle = bundle_paths(&cert_dir);

    let domains_hash_path = cert_dir.join("linuxdo-accelerator-domains.sha256");
    let current_hash = domains_hash(&config.certificate_domains);

    if bundle_all_exist(&bundle) {
        if let Ok(saved_hash) = fs::read_to_string(&domains_hash_path) {
            if saved_hash.trim() == current_hash
                && bundle_is_current(&bundle, config)
            {
                return Ok(bundle);
            }
        }
    }

    remove_existing_bundle_files(&bundle)?;

    let ca_cert = generate_ca(config, &bundle)?;
    generate_server_cert(config, &bundle, &ca_cert)?;

    fs::write(&domains_hash_path, &current_hash)
        .with_context(|| format!("failed to write {}", domains_hash_path.display()))?;

    Ok(bundle)
}

fn bundle_all_exist(bundle: &CertificateBundle) -> bool {
    bundle.ca_cert_path.exists() && bundle.server_cert_path.exists() && bundle.server_key_path.exists()
}

/// 已存在的证书是否仍然可用：域名哈希之外还要检查 CN 与有效期。
///
/// 旧实现只看“三个文件存在 + 域名哈希一致”，因此修改 `ca_common_name` /
/// `server_common_name` 不会重签，证书一年后过期也会一直复用。
fn bundle_is_current(bundle: &CertificateBundle, config: &AppConfig) -> bool {
    let renew_before = time::OffsetDateTime::now_utc().unix_timestamp()
        + RENEW_BEFORE_DAYS * 24 * 60 * 60;
    let certificates = [
        (&bundle.ca_cert_path, config.ca_common_name.as_str()),
        (&bundle.server_cert_path, config.server_common_name.as_str()),
    ];

    for (path, expected_common_name) in certificates {
        let Ok((common_name, not_after)) = certificate_metadata(path) else {
            return false;
        };
        if common_name.as_deref() != Some(expected_common_name) || not_after <= renew_before {
            return false;
        }
    }

    true
}

fn certificate_metadata(path: &Path) -> Result<(Option<String>, i64)> {
    let bytes = fs::read(path)
        .with_context(|| format!("failed to read certificate {}", path.display()))?;
    let (_, pem) = x509_parser::pem::parse_x509_pem(&bytes)
        .map_err(|error| anyhow!("failed to parse PEM {}: {error:?}", path.display()))?;
    let (_, certificate) = x509_parser::parse_x509_certificate(&pem.contents)
        .map_err(|error| anyhow!("failed to parse X.509 {}: {error:?}", path.display()))?;
    let common_name = certificate
        .subject()
        .iter_common_name()
        .next()
        .and_then(|name| name.as_str().ok())
        .map(str::to_owned);
    Ok((common_name, certificate.validity().not_after.timestamp()))
}

fn domains_hash(domains: &[String]) -> String {
    let mut hasher = DefaultHasher::new();
    domains.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn generate_ca(config: &AppConfig, bundle: &CertificateBundle) -> Result<Certificate> {
    let (ca_not_before, ca_not_after) = validity_window(CA_VALIDITY_DAYS)?;
    let mut ca_params = CertificateParams::default();
    ca_params.alg = &rcgen::PKCS_ECDSA_P256_SHA256;
    ca_params.not_before = ca_not_before;
    ca_params.not_after = ca_not_after;
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.distinguished_name = DistinguishedName::new();
    ca_params
        .distinguished_name
        .push(DnType::CommonName, config.ca_common_name.clone());
    ca_params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
    ];

    let ca_cert = Certificate::from_params(ca_params).context("failed to generate root CA")?;

    fs::write(
        &bundle.ca_cert_path,
        ca_cert
            .serialize_pem()
            .context("failed to serialize root CA")?,
    )
    .with_context(|| format!("failed to write {}", bundle.ca_cert_path.display()))?;
    sync_user_ownership(&bundle.ca_cert_path)?;

    Ok(ca_cert)
}

fn generate_server_cert(
    config: &AppConfig,
    bundle: &CertificateBundle,
    ca_cert: &Certificate,
) -> Result<()> {
    let (server_not_before, server_not_after) = validity_window(SERVER_VALIDITY_DAYS)?;
    let mut server_params = CertificateParams::new(config.certificate_domains.clone());
    server_params.alg = &rcgen::PKCS_ECDSA_P256_SHA256;
    server_params.not_before = server_not_before;
    server_params.not_after = server_not_after;
    server_params.distinguished_name = DistinguishedName::new();
    server_params
        .distinguished_name
        .push(DnType::CommonName, config.server_common_name.clone());
    server_params.is_ca = IsCa::ExplicitNoCa;
    server_params.use_authority_key_identifier_extension = true;
    server_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    server_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];

    let server_cert =
        Certificate::from_params(server_params).context("failed to generate server cert")?;

    fs::write(
        &bundle.server_cert_path,
        server_cert
            .serialize_pem_with_signer(ca_cert)
            .context("failed to sign server cert")?,
    )
    .with_context(|| format!("failed to write {}", bundle.server_cert_path.display()))?;
    fs::write(
        &bundle.server_key_path,
        server_cert.serialize_private_key_pem(),
    )
    .with_context(|| format!("failed to write {}", bundle.server_key_path.display()))?;
    sync_user_ownership(&bundle.server_cert_path)?;
    sync_user_ownership(&bundle.server_key_path)?;

    Ok(())
}

fn remove_existing_bundle_files(bundle: &CertificateBundle) -> Result<()> {
    for path in [
        &bundle.ca_cert_path,
        &bundle.server_cert_path,
        &bundle.server_key_path,
    ] {
        match fs::remove_file(path) {
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("failed to remove {}", path.display()));
            }
        }
    }
    Ok(())
}

fn validity_window(valid_days: i64) -> Result<(OffsetDateTime, OffsetDateTime)> {
    let now = OffsetDateTime::now_utc();
    let not_before = now
        .checked_sub(Duration::days(1))
        .ok_or_else(|| anyhow!("failed to compute certificate not_before"))?;
    let not_after = now
        .checked_add(Duration::days(valid_days))
        .ok_or_else(|| anyhow!("failed to compute certificate not_after"))?;
    Ok((not_before, not_after))
}

#[cfg(test)]
mod tests {
    use super::{bundle_is_current, ensure_bundle};
    use crate::config::AppConfig;

    #[test]
    fn existing_bundle_is_invalidated_by_common_name_change() {
        let root = std::env::temp_dir().join(format!(
            "linuxdo-accelerator-cert-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let config = AppConfig::default();
        let bundle = ensure_bundle(&config, &root).unwrap();
        assert!(bundle_is_current(&bundle, &config));

        let mut changed = config.clone();
        changed.server_common_name = "changed.example".to_string();
        assert!(!bundle_is_current(&bundle, &changed));

        let _ = std::fs::remove_dir_all(&root);
    }
}
