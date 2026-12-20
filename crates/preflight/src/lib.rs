use hickory_resolver::{
    config::{ResolverConfig, ResolverOpts},
    TokioAsyncResolver,
};
use regex::Regex;
use serde::Serialize;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_native_tls::TlsConnector;

#[derive(Debug, Clone, Serialize)]
pub struct PreflightReport {
    pub targets: Vec<String>,
    pub dns: Vec<DnsResult>,
    pub certificates: Vec<CertificateResult>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DnsResult {
    pub target: String,
    pub addresses: Vec<String>,
    pub mx: Vec<String>,
    pub txt: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CertificateResult {
    pub target: String,
    pub expires_at: Option<String>,
    pub error: Option<String>,
}

pub fn extract_targets(context: &str) -> Vec<String> {
    let domain = Regex::new(r"(?i)(?:[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?\.)+(?:[A-Za-z]{2,63})")
        .expect("built-in target regex");
    let ip = Regex::new(r"(?:25[0-5]|2[0-4][0-9]|1?[0-9][0-9]?)(?:\.(?:25[0-5]|2[0-4][0-9]|1?[0-9][0-9]?)){3}")
        .expect("built-in IP regex");

    let mut targets: Vec<String> = domain
        .find_iter(context)
        .map(|m| m.as_str().trim_end_matches('.').to_ascii_lowercase())
        .chain(ip.find_iter(context).map(|m| m.as_str().to_string()))
        .filter(|target| !target.is_empty())
        .collect();
    targets.sort();
    targets.dedup();
    targets.truncate(5);
    targets
}

async fn dns_lookup(resolver: &TokioAsyncResolver, target: &str) -> DnsResult {
    let addresses = match resolver.lookup_ip(target).await {
        Ok(lookup) => lookup.iter().map(|ip| ip.to_string()).collect(),
        Err(error) => {
            return DnsResult {
                target: target.to_string(),
                addresses: Vec::new(),
                mx: Vec::new(),
                txt: Vec::new(),
                error: Some(error.to_string()),
            }
        }
    };

    let mx = resolver
        .mx_lookup(target)
        .await
        .map(|lookup| lookup.iter().map(|record| record.to_string()).collect())
        .unwrap_or_default();
    let txt = resolver
        .txt_lookup(target)
        .await
        .map(|lookup| lookup.iter().map(|record| record.to_string()).collect())
        .unwrap_or_default();

    DnsResult {
        target: target.to_string(),
        addresses,
        mx,
        txt,
        error: None,
    }
}

async fn certificate_expiry(target: &str) -> CertificateResult {
    if target.parse::<std::net::IpAddr>().is_ok() {
        return CertificateResult {
            target: target.to_string(),
            expires_at: None,
            error: Some("certificate check skipped for IP target".into()),
        };
    }

    let tcp = match tokio::time::timeout(
        Duration::from_secs(3),
        TcpStream::connect((target, 443)),
    )
    .await
    {
        Ok(Ok(stream)) => stream,
        Ok(Err(error)) => {
            return CertificateResult {
                target: target.to_string(),
                expires_at: None,
                error: Some(error.to_string()),
            }
        }
        Err(_) => {
            return CertificateResult {
                target: target.to_string(),
                expires_at: None,
                error: Some("TLS connection timed out".into()),
            }
        }
    };

    let connector = match native_tls::TlsConnector::builder().build() {
        Ok(connector) => TlsConnector::from(connector),
        Err(error) => {
            return CertificateResult {
                target: target.to_string(),
                expires_at: None,
                error: Some(error.to_string()),
            }
        }
    };
    let tls = match tokio::time::timeout(
        Duration::from_secs(3),
        connector.connect(target, tcp),
    )
    .await
    {
        Ok(Ok(stream)) => stream,
        Ok(Err(error)) => {
            return CertificateResult {
                target: target.to_string(),
                expires_at: None,
                error: Some(error.to_string()),
            }
        }
        Err(_) => {
            return CertificateResult {
                target: target.to_string(),
                expires_at: None,
                error: Some("TLS handshake timed out".into()),
            }
        }
    };

    match tls.get_ref().peer_certificate() {
        Ok(Some(cert)) => match cert.to_der() {
            Ok(der) => match x509_parser::parse_x509_certificate(&der) {
                Ok((_, certificate)) => CertificateResult {
                    target: target.to_string(),
                    expires_at: Some(certificate.tbs_certificate.validity.not_after.to_string()),
                    error: None,
                },
                Err(error) => CertificateResult {
                    target: target.to_string(),
                    expires_at: None,
                    error: Some(error.to_string()),
                },
            },
            Err(error) => CertificateResult {
                target: target.to_string(),
                expires_at: None,
                error: Some(error.to_string()),
            },
        },
        Ok(None) => CertificateResult {
            target: target.to_string(),
            expires_at: None,
            error: Some("peer certificate unavailable".into()),
        },
        Err(error) => CertificateResult {
            target: target.to_string(),
            expires_at: None,
            error: Some(error.to_string()),
        },
    }
}

pub async fn run(context: &str) -> anyhow::Result<PreflightReport> {
    let targets = extract_targets(context);
    let resolver = TokioAsyncResolver::tokio(ResolverConfig::default(), ResolverOpts::default());

    let mut dns = Vec::new();
    let mut certificates = Vec::new();
    for target in &targets {
        if target.parse::<std::net::IpAddr>().is_ok() {
            dns.push(DnsResult {
                target: target.clone(),
                addresses: vec![target.clone()],
                mx: Vec::new(),
                txt: Vec::new(),
                error: None,
            });
        } else {
            dns.push(dns_lookup(&resolver, target).await);
            certificates.push(certificate_expiry(target).await);
        }
    }

    Ok(PreflightReport {
        targets,
        dns,
        certificates,
        warnings: Vec::new(),
    })
}

pub fn prompt_evidence(report: &PreflightReport) -> String {
    serde_json::to_string_pretty(report).unwrap_or_else(|_| "pre-flight evidence unavailable".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_domains_ips_and_deduplicates() {
        let targets = extract_targets("mail.Example.com failed for 192.0.2.10 and mail.example.com");
        assert_eq!(targets, vec!["192.0.2.10", "mail.example.com"]);
    }
}
