//! 多线路边缘优选。
//!
//! 参考 CFluxDo / fluxdo_doh 的本地优选思路：候选 IP 来自多个来源，并发做
//! ECH 握手并请求 `/cdn-cgi/trace`，只有响应声明 `h=<目标站>` 的节点才算通过。
//! 胜出的节点会被固定下来，所有被接管域名共用它，避免 Cloudflare 看到不同
//! 出口地址而反复触发验证或让登录态失效。

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 用系统 DNS / DoH 找 Cloudflare 边缘时的常见大厂站点。
pub const VENDOR_DOMAINS: &[&str] = &[
    "www.visa.com.hk",
    "www.visa.com.sg",
    "www.visa.com.tw",
    "openai.com",
    "www.shopify.com",
    "www.digitalocean.com",
    "www.udemy.com",
    "icook.tw",
    "japan.com",
];

/// Cloudflare 公布的回源/边缘网段。
pub const CLOUDFLARE_RANGES: &[&str] = &[
    "173.245.48.0/20",
    "103.21.244.0/22",
    "103.22.200.0/22",
    "103.31.4.0/22",
    "141.101.64.0/18",
    "108.162.192.0/18",
    "190.93.240.0/20",
    "188.114.96.0/20",
    "197.234.240.0/22",
    "198.41.128.0/17",
    "162.158.0.0/15",
    "104.16.0.0/13",
    "104.24.0.0/14",
    "172.64.0.0/13",
    "131.0.72.0/22",
    "2400:cb00::/32",
    "2606:4700::/32",
    "2803:f800::/32",
    "2405:b500::/32",
    "2405:8100::/32",
    "2a06:98c0::/29",
    "2c0f:f248::/32",
];

pub const MAX_CANDIDATES: usize = 32;
pub const WINNER_FAIL_THRESHOLD: usize = 2;
pub const WINNER_FAIL_WINDOW: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateSource {
    Custom,
    Own,
    Vendor,
    System,
    Sampled,
}

impl CandidateSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::Own => "doh",
            Self::Vendor => "vendor-dns",
            Self::System => "system-dns",
            Self::Sampled => "cloudflare-range",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub ip: IpAddr,
    pub source: CandidateSource,
}

#[derive(Clone, Debug)]
pub struct EdgeWinner {
    pub ip: IpAddr,
    pub probe_host: String,
    pub source: CandidateSource,
    pub latency: Duration,
    pub selected_at: Instant,
}

#[derive(Clone, Debug)]
pub struct ProbeSuccess {
    pub candidate: Candidate,
    pub latency: Duration,
}

/// 在已经验证通过的候选里选赢家。
///
/// 规则与 CFluxDo 对齐：用户自定义节点只要有一台能通就优先；其余情况按已有
/// 地址族亲和（没有则按配置偏好）优先，族内取延迟最低者。若亲和族全部失败，
/// 才允许另一族接管，避免 Cloudflare 出口在下一次请求时静默变化。
pub fn choose_winner(
    successes: Vec<ProbeSuccess>,
    family_affinity: Option<bool>,
    prefer_ipv6: bool,
) -> Option<ProbeSuccess> {
    if successes.is_empty() {
        return None;
    }

    let custom = successes
        .iter()
        .filter(|success| success.candidate.source == CandidateSource::Custom)
        .cloned()
        .collect::<Vec<_>>();
    let mut pool = if custom.is_empty() {
        successes
    } else {
        custom
    };

    let desired_family = family_affinity.unwrap_or(prefer_ipv6);
    let preferred = pool
        .iter()
        .filter(|success| success.candidate.ip.is_ipv6() == desired_family)
        .cloned()
        .collect::<Vec<_>>();
    if !preferred.is_empty() {
        pool = preferred;
    }

    pool.into_iter()
        .min_by_key(|success| success.latency)
}

pub fn deduplicate_candidates(
    candidates: impl IntoIterator<Item = Candidate>,
    limit: usize,
) -> Vec<Candidate> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for candidate in candidates {
        if result.len() >= limit {
            break;
        }
        if seen.insert(candidate.ip) {
            result.push(candidate);
        }
    }
    result
}

/// 将 trace 正文按行解析，`h=` 必须与目标主机完全一致。
pub fn trace_matches(body: &str, host: &str) -> bool {
    body.lines()
        .any(|line| line.trim_end().strip_prefix("h=") == Some(host))
}

pub fn is_cloudflare_ip(ip: IpAddr) -> bool {
    CLOUDFLARE_RANGES.iter().any(|cidr| {
        match (ip, parse_cidr(cidr)) {
            (IpAddr::V4(ip), Some(Cidr::V4 { network, prefix })) => {
                ipv4_in_prefix(ip, network, prefix)
            }
            (IpAddr::V6(ip), Some(Cidr::V6 { network, prefix })) => {
                ipv6_in_prefix(ip, network, prefix)
            }
            _ => false,
        }
    })
}

pub fn sample_cloudflare_ips(seed: u64, v4_count: usize, v6_count: usize) -> Vec<IpAddr> {
    let mut rng = SplitMix64::new(seed);
    let v4_ranges = CLOUDFLARE_RANGES
        .iter()
        .filter_map(|cidr| match parse_cidr(cidr) {
            Some(Cidr::V4 { network, prefix }) => Some((network, prefix)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let v6_ranges = CLOUDFLARE_RANGES
        .iter()
        .filter_map(|cidr| match parse_cidr(cidr) {
            Some(Cidr::V6 { network, prefix }) => Some((network, prefix)),
            _ => None,
        })
        .collect::<Vec<_>>();

    let mut result = Vec::with_capacity(v4_count + v6_count);
    if !v4_ranges.is_empty() {
        for _ in 0..v4_count {
            let index = (rng.next() as usize) % v4_ranges.len();
            let (network, prefix) = v4_ranges[index];
            let host_mask = if prefix >= 32 {
                0
            } else {
                u32::MAX >> prefix
            };
            let offset = (rng.next() as u32) & host_mask;
            result.push(IpAddr::V4(Ipv4Addr::from(network | offset)));
        }
    }
    if !v6_ranges.is_empty() {
        for _ in 0..v6_count {
            let index = (rng.next() as usize) % v6_ranges.len();
            let (network, prefix) = v6_ranges[index];
            let host_mask = if prefix >= 128 {
                0
            } else {
                u128::MAX >> prefix
            };
            let random = u128::from(rng.next()) << 64 | u128::from(rng.next());
            result.push(IpAddr::V6(Ipv6Addr::from(network | (random & host_mask))));
        }
    }
    result
}

pub fn sort_for_family(candidates: &mut [Candidate], prefer_ipv6: bool) {
    candidates.sort_by_key(|candidate| candidate.ip.is_ipv6() != prefer_ipv6);
}

#[derive(Default)]
struct EdgePoolState {
    winner: Option<EdgeWinner>,
    failures: Vec<Instant>,
    family_affinity: Option<bool>,
    last_refresh_attempt: Option<Instant>,
}

/// 跨请求共享的边缘选择状态。
#[derive(Default)]
pub struct EdgePool {
    state: Mutex<EdgePoolState>,
}

impl EdgePool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn winner(&self) -> Option<EdgeWinner> {
        self.state.lock().ok()?.winner.clone()
    }

    pub fn family_affinity(&self) -> Option<bool> {
        self.state.lock().ok()?.family_affinity
    }

    /// 是否允许开始一轮新的优选。`force` 用于启动时立即执行。
    pub fn begin_refresh(&self, min_interval: Duration, force: bool) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let now = Instant::now();
        if !force
            && state
                .last_refresh_attempt
                .is_some_and(|last| now.duration_since(last) < min_interval)
        {
            return false;
        }
        state.last_refresh_attempt = Some(now);
        true
    }

    pub fn set_winner(&self, winner: EdgeWinner) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.family_affinity = Some(winner.ip.is_ipv6());
        state.failures.clear();
        state.winner = Some(winner);
    }

    /// 上报一次从赢家地址发出的请求失败；窗口内连续失败达到阈值后解除固定。
    pub fn note_failure(&self, ip: IpAddr) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let Some(winner) = state.winner.as_ref() else {
            return false;
        };
        if winner.ip != ip {
            return false;
        }
        let now = Instant::now();
        state
            .failures
            .retain(|at| now.saturating_duration_since(*at) < WINNER_FAIL_WINDOW);
        state.failures.push(now);
        if state.failures.len() < WINNER_FAIL_THRESHOLD {
            return false;
        }
        state.winner = None;
        state.failures.clear();
        true
    }
}

enum Cidr {
    V4 { network: u32, prefix: u32 },
    V6 { network: u128, prefix: u32 },
}

fn parse_cidr(value: &str) -> Option<Cidr> {
    let (address, prefix) = value.split_once('/')?;
    let prefix = prefix.parse::<u32>().ok()?;
    if let Ok(ip) = address.parse::<Ipv4Addr>() {
        if prefix > 32 {
            return None;
        }
        let mask = if prefix == 0 {
            0
        } else {
            u32::MAX << (32 - prefix)
        };
        return Some(Cidr::V4 {
            network: u32::from(ip) & mask,
            prefix,
        });
    }
    if let Ok(ip) = address.parse::<Ipv6Addr>() {
        if prefix > 128 {
            return None;
        }
        let mask = if prefix == 0 {
            0
        } else {
            u128::MAX << (128 - prefix)
        };
        return Some(Cidr::V6 {
            network: u128::from(ip) & mask,
            prefix,
        });
    }
    None
}

fn ipv4_in_prefix(ip: Ipv4Addr, network: u32, prefix: u32) -> bool {
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    (u32::from(ip) & mask) == network
}

fn ipv6_in_prefix(ip: Ipv6Addr, network: u128, prefix: u32) -> bool {
    let mask = if prefix == 0 {
        0
    } else {
        u128::MAX << (128 - prefix)
    };
    (u128::from(ip) & mask) == network
}

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.state;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_matches_exact_host_only() {
        assert!(trace_matches("ip=1.2.3.4\nh=linux.do\n", "linux.do"));
        assert!(!trace_matches("h=linux.do.evil.test\n", "linux.do"));
        assert!(!trace_matches("h=idcflare.com\n", "linux.do"));
    }

    #[test]
    fn cloudflare_sampling_stays_inside_published_ranges() {
        let sampled = sample_cloudflare_ips(42, 20, 20);
        assert_eq!(sampled.len(), 40);
        assert!(sampled.iter().all(|ip| is_cloudflare_ip(*ip)));
        assert!(sampled.iter().any(|ip| ip.is_ipv4()));
        assert!(sampled.iter().any(|ip| ip.is_ipv6()));
    }

    #[test]
    fn dedupe_keeps_first_source_and_respects_limit() {
        let candidates = vec![
            Candidate {
                ip: "104.16.0.1".parse().unwrap(),
                source: CandidateSource::Custom,
            },
            Candidate {
                ip: "104.16.0.1".parse().unwrap(),
                source: CandidateSource::Vendor,
            },
            Candidate {
                ip: "2606:4700::1".parse().unwrap(),
                source: CandidateSource::Sampled,
            },
        ];
        let deduped = deduplicate_candidates(candidates, 1);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].source, CandidateSource::Custom);
    }

    #[test]
    fn winner_is_demoted_after_repeated_failures() {
        let pool = EdgePool::new();
        let ip = "104.16.0.1".parse().unwrap();
        pool.set_winner(EdgeWinner {
            ip,
            probe_host: "linux.do".to_string(),
            source: CandidateSource::Vendor,
            latency: Duration::from_millis(10),
            selected_at: Instant::now(),
        });
        assert!(!pool.note_failure(ip));
        assert!(pool.note_failure(ip));
        assert!(pool.winner().is_none());
        assert_eq!(pool.family_affinity(), Some(false));
    }

    #[test]
    fn refresh_attempt_respects_cooldown_unless_forced() {
        let pool = EdgePool::new();
        assert!(pool.begin_refresh(Duration::from_secs(60), false));
        assert!(!pool.begin_refresh(Duration::from_secs(60), false));
        assert!(pool.begin_refresh(Duration::from_secs(60), true));
    }

    #[test]
    fn choose_winner_prefers_custom_then_family_then_latency() {
        let v4_fast = ProbeSuccess {
            candidate: Candidate {
                ip: "104.16.0.1".parse().unwrap(),
                source: CandidateSource::Vendor,
            },
            latency: Duration::from_millis(5),
        };
        let v4_custom = ProbeSuccess {
            candidate: Candidate {
                ip: "104.16.0.2".parse().unwrap(),
                source: CandidateSource::Custom,
            },
            latency: Duration::from_millis(80),
        };
        let v6_fast = ProbeSuccess {
            candidate: Candidate {
                ip: "2606:4700::1".parse().unwrap(),
                source: CandidateSource::Vendor,
            },
            latency: Duration::from_millis(10),
        };

        let winner = choose_winner(
            vec![v4_fast.clone(), v4_custom.clone(), v6_fast.clone()],
            Some(false),
            true,
        )
        .unwrap();
        assert_eq!(winner.candidate.ip, v4_custom.candidate.ip);

        let winner = choose_winner(
            vec![v4_fast.clone(), v6_fast.clone()],
            Some(false),
            true,
        )
        .unwrap();
        assert_eq!(winner.candidate.ip, v4_fast.candidate.ip);

        let winner = choose_winner(
            vec![v4_fast, v6_fast],
            Some(true),
            false,
        )
        .unwrap();
        assert!(winner.candidate.ip.is_ipv6());
    }
}
