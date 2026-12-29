use std::collections::HashMap;
use std::convert::Infallible;
use std::fs::File;
use std::io::BufReader;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use bytes::Bytes;
use http::header::{HOST, LOCATION};
use http::{HeaderMap, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::client::conn::http1 as client_http1;
use hyper::client::conn::http2 as client_http2;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto;
use reqwest::Client;
use rustls::client::{EchConfig, EchMode};
use rustls::crypto::{aws_lc_rs, ring};
use rustls::pki_types::{EchConfigListBytes, ServerName};
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio::sync::{Mutex as AsyncMutex, RwLock, watch};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::{ClientConfig, RootCertStore};

use crate::certs::CertificateBundle;
use crate::config::AppConfig;
use crate::edge::{
    self, Candidate, CandidateSource, EdgePool, EdgeWinner, ProbeSuccess, VENDOR_DOMAINS,
};
use crate::paths::AppPaths;
use crate::runtime_log;
use crate::state;

struct AppState {
    config: AppConfig,
    paths: AppPaths,
    doh_client: Client,
    upstream_tls_connector: TlsConnector,
    upstream_roots: RootCertStore,
    resolve_cache: RwLock<HashMap<ResolveCacheKey, CachedResolvedUpstream>>,
    doh_cache: RwLock<HashMap<DohCacheKey, CachedDohAnswers>>,
    /// 最近失败的 DoH 端点 -> 冷却到期时间。失败的端点短期内跳过，避免每个
    /// 请求都先撞一遍坏端点（例如不支持 HTTPS RR 的 DoH，见上游 #6）。
    doh_endpoint_cooldown: RwLock<HashMap<String, Instant>>,
    /// 同一个 (host, record_type) 的并发 DoH 查询共享一把锁，避免重复请求。
    doh_inflight: RwLock<HashMap<DohCacheKey, Arc<AsyncMutex<()>>>>,
    preferred_upstream_addr: RwLock<HashMap<ResolveCacheKey, SocketAddr>>,
    upstream_h2_pool: RwLock<HashMap<H2PoolKey, client_http2::SendRequest<Full<Bytes>>>>,
    edge_pool: EdgePool,
    edge_refresh_running: AtomicBool,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct H2PoolKey {
    host: String,
    addr: SocketAddr,
}

#[derive(Clone, Debug)]
struct ResolvedUpstream {
    addrs: Vec<SocketAddr>,
    ech_config: Option<EchConfig>,
    /// 通过 `dns_hosts` 强制到 IP 或目标是 IP 字面量时，允许不携带 ECH
    /// 直接做普通 TLS（只对用户显式覆盖解析的场景开放）。
    allow_plain_sni: bool,
    /// 是否允许应用全局优选赢家；用户显式指定的地址不参与。
    edge_eligible: bool,
    /// 当前地址列表是否由全局赢家首先固定。
    edge_pinned: bool,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct ResolveCacheKey {
    host: String,
    port: u16,
}

#[derive(Clone)]
struct CachedResolvedUpstream {
    upstream: ResolvedUpstream,
    expires_at: Instant,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct DohCacheKey {
    host: String,
    record_type: String,
}

#[derive(Clone, Debug)]
struct CachedDohAnswers {
    answers: Vec<DohAnswer>,
    expires_at: Instant,
}

struct UpstreamResponse {
    response: Response<Incoming>,
    negotiated_protocol: &'static str,
}

#[derive(Debug, Default)]
struct HttpsServiceBinding {
    priority: u16,
    target_name: Option<String>,
    ech_config_list: Option<Vec<u8>>,
    ech_public_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DohJsonResponse {
    #[serde(rename = "Status")]
    status: Option<u32>,
    #[serde(rename = "Answer")]
    answers: Option<Vec<DohAnswer>>,
}

#[derive(Debug, Clone, Deserialize)]
struct DohAnswer {
    #[serde(rename = "type")]
    record_type: u16,
    #[serde(rename = "TTL")]
    ttl: Option<u32>,
    data: String,
}
const FALLBACK_RESOLVE_CACHE_TTL: Duration = Duration::from_secs(300);
const DOH_CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const DOH_REQUEST_TIMEOUT: Duration = Duration::from_secs(6);
const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const DOH_ENDPOINT_COOLDOWN: Duration = Duration::from_secs(60);
const DOH_CACHE_MAX_ENTRIES: usize = 512;
const RESOLVE_CACHE_MAX_ENTRIES: usize = 512;

pub async fn run_proxy(
    config: AppConfig,
    paths: AppPaths,
    bundle: CertificateBundle,
    shutdown_rx: watch::Receiver<bool>,
) -> Result<()> {
    let doh_client = Client::builder()
        .connect_timeout(DOH_CONNECT_TIMEOUT)
        .timeout(DOH_REQUEST_TIMEOUT)
        .pool_idle_timeout(Duration::from_secs(30))
        .tcp_keepalive(Duration::from_secs(30))
        .build()
        .context("failed to build DoH client")?;
    let upstream_roots = RootCertStore::from_iter(
        webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
    );
    let provider = aws_lc_rs::default_provider();
    let mut upstream_tls_config = ClientConfig::builder_with_provider(provider.into())
        .with_safe_default_protocol_versions()
        .context("failed to configure upstream TLS versions")?
        .with_root_certificates(upstream_roots.clone())
        .with_no_client_auth();
    upstream_tls_config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let state = Arc::new(AppState {
        config,
        paths,
        doh_client,
        upstream_tls_connector: TlsConnector::from(Arc::new(upstream_tls_config)),
        upstream_roots,
        resolve_cache: RwLock::new(HashMap::new()),
        doh_cache: RwLock::new(HashMap::new()),
        doh_endpoint_cooldown: RwLock::new(HashMap::new()),
        doh_inflight: RwLock::new(HashMap::new()),
        preferred_upstream_addr: RwLock::new(HashMap::new()),
        upstream_h2_pool: RwLock::new(HashMap::new()),
        edge_pool: EdgePool::new(),
        edge_refresh_running: AtomicBool::new(false),
    });
    let http_state = state.clone();
    let https_state = state.clone();

    let http_address = format!("{}:{}", state.config.listen_host, state.config.http_port);
    let http_listener = TcpListener::bind(&http_address)
        .await
        .with_context(|| {
            bind_error_context(
                "failed to bind HTTP listener",
                &http_address,
                state.config.http_port,
            )
        })?;
    let https_address = format!("{}:{}", state.config.listen_host, state.config.https_port);
    let https_listener = TcpListener::bind(&https_address)
        .await
        .with_context(|| {
            bind_error_context(
                "failed to bind HTTPS listener",
                &https_address,
                state.config.https_port,
            )
        })?;
    let acceptor = build_tls_acceptor(&bundle)?;

    let pid = std::process::id();
    state::write_pid(&state.paths, pid)?;
    state::mark_running(&state.paths, pid)?;

    println!("http redirect listening on http://{http_address}");
    println!("https proxy listening on https://{https_address}");

    spawn_edge_refresh(&state, true);

    tokio::try_join!(
        serve_http_redirect(http_listener, http_state, shutdown_rx.clone()),
        serve_https_proxy(https_listener, acceptor, https_state, shutdown_rx)
    )?;

    Ok(())
}

async fn serve_http_redirect(
    listener: TcpListener,
    state: Arc<AppState>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<()> {
    loop {
        let (stream, _) = tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
                continue;
            }
            result = listener.accept() => {
                result.context("failed to accept HTTP socket")?
            }
        };
        let state = state.clone();

        tokio::spawn(async move {
            let service = service_fn(move |request| redirect_handler(request, state.clone()));
            if let Err(error) = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await
            {
                eprintln!("http redirect connection error: {error}");
            }
        });
    }

    Ok(())
}

fn build_tls_acceptor(bundle: &CertificateBundle) -> Result<TlsAcceptor> {
    let certs = load_certificate_chain(bundle)?;
    let key = load_private_key(&bundle.server_key_path)?;
    let provider = ring::default_provider();

    let mut tls_config = ServerConfig::builder_with_provider(provider.into())
        .with_safe_default_protocol_versions()
        .context("failed to configure rustls protocol versions")?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .context("failed to build rustls server config")?;
    tls_config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

    Ok(TlsAcceptor::from(Arc::new(tls_config)))
}

async fn serve_https_proxy(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    state: Arc<AppState>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<()> {
    loop {
        let (stream, _) = tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
                continue;
            }
            result = listener.accept() => {
                result.context("failed to accept HTTPS socket")?
            }
        };
        let acceptor = acceptor.clone();
        let state = state.clone();

        tokio::spawn(async move {
            let tls_stream = match acceptor.accept(stream).await {
                Ok(stream) => stream,
                Err(error) => {
                    eprintln!("tls accept error: {error}");
                    return;
                }
            };

            let service = service_fn(move |request| proxy_handler(request, state.clone()));
            let mut builder = auto::Builder::new(TokioExecutor::new());
            builder.http1().keep_alive(true);
            builder.http2().adaptive_window(true);
            builder.http2().keep_alive_interval(None);
            if let Err(error) = builder
                .serve_connection(TokioIo::new(tls_stream), service)
                .await
            {
                eprintln!("https proxy connection error: {error}");
            }
        });
    }

    Ok(())
}

async fn redirect_handler(
    request: Request<Incoming>,
    state: Arc<AppState>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let host = extract_host(request.headers(), request.uri(), &state.config)
        .unwrap_or_else(|| state.config.server_common_name.clone());
    let path = request
        .uri()
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or("/");

    let port = if state.config.https_port == 443 {
        String::new()
    } else {
        format!(":{}", state.config.https_port)
    };
    let location = format!("https://{host}{port}{path}");

    Ok(Response::builder()
        .status(StatusCode::MOVED_PERMANENTLY)
        .header(LOCATION, location)
        .body(Full::new(Bytes::new()))
        .unwrap())
}

async fn proxy_handler(
    request: Request<Incoming>,
    state: Arc<AppState>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let host = match extract_host(request.headers(), request.uri(), &state.config) {
        Some(host) => host,
        None => {
            return Ok(simple_response(
                StatusCode::BAD_REQUEST,
                "missing Host header",
            ));
        }
    };

    if !state.config.matches_proxy_host(&host) {
        return Ok(simple_response(
            StatusCode::BAD_GATEWAY,
            "host is not managed by linuxdo-accelerator",
        ));
    }

    match forward_request(request, &state, &host).await {
        Ok(response) => Ok(response),
        Err(error) => Ok(simple_response(
            StatusCode::BAD_GATEWAY,
            &format!("upstream request failed: {error:#}"),
        )),
    }
}

async fn forward_request(
    request: Request<Incoming>,
    state: &Arc<AppState>,
    request_host: &str,
) -> Result<Response<Full<Bytes>>> {
    let upstream_url = reqwest::Url::parse(&state.config.upstream)
        .with_context(|| format!("failed to parse upstream URL {}", state.config.upstream))?;
    let upstream_scheme = upstream_url.scheme().to_string();
    let upstream_port = upstream_url
        .port_or_known_default()
        .ok_or_else(|| anyhow::anyhow!("upstream URL is missing port"))?;
    let path_and_query = request
        .uri()
        .path_and_query()
        .map(|value| value.as_str().to_string())
        .unwrap_or_else(|| "/".to_string());

    let method: Method = request.method().clone();
    let headers = request.headers().clone();
    let body = request
        .into_body()
        .collect()
        .await
        .context("failed to read inbound request body")?
        .to_bytes();

    let upstream_response = dispatch_upstream_request(
        state,
        &upstream_scheme,
        request_host,
        upstream_port,
        method,
        headers,
        body,
        &path_and_query,
    )
    .await?;

    let status = upstream_response.response.status();
    let headers = upstream_response.response.headers().clone();
    let body = upstream_response
        .response
        .into_body()
        .collect()
        .await
        .context("failed to read upstream response body")?
        .to_bytes();

    let mut response_builder = Response::builder().status(status);
    for (name, value) in headers.iter() {
        if should_skip_response_header(name.as_str()) {
            continue;
        }
        response_builder = response_builder.header(name, value);
    }

    Ok(response_builder
        .body(Full::new(body))
        .unwrap_or_else(|_| simple_response(StatusCode::BAD_GATEWAY, "failed to build response")))
}

async fn dispatch_upstream_request(
    state: &Arc<AppState>,
    upstream_scheme: &str,
    request_host: &str,
    upstream_port: u16,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
    path_and_query: &str,
) -> Result<UpstreamResponse> {
    let use_tls = upstream_scheme.eq_ignore_ascii_case("https");
    let upstream = resolve_upstream(state, request_host, upstream_port, use_tls).await?;
    if state.config.edge_pool
        && state.config.edge_node_override().is_none()
        && state.edge_pool.winner().is_none()
    {
        spawn_edge_refresh(state, false);
    }
    let ech_config = upstream.ech_config.clone();
    if upstream_scheme.eq_ignore_ascii_case("https")
        && ech_config.is_none()
        && !upstream.allow_plain_sni
    {
        anyhow::bail!(
            "ECH 强制模式：{request_host} 未提供可用的 ECH 配置；\
             请先在配置中设置支持 HTTPS RR 的 DoH，或显式用 dns_hosts 覆盖地址"
        );
    }

    let mut last_error = None;
    let mut attempted: Vec<SocketAddr> = Vec::new();
    let retryable = is_idempotent_method(&method);

    // 非幂等请求（POST/PUT/PATCH/DELETE）可以在建连阶段安全地尝试多个候选，
    // 但 HTTP 请求只发送一次，绝不在请求可能已经到达上游后换地址重发，
    // 否则论坛发帖、回复、点赞等操作可能重复。
    if !retryable {
        let mut last_error = None;
        for addr in upstream.addrs.iter().copied() {
            log_upstream_attempt(
                state,
                request_host,
                path_and_query,
                upstream_scheme,
                &upstream,
                addr,
                false,
            );
            let tcp = match connect_tcp(addr).await {
                Ok(tcp) => tcp,
                Err(error) => {
                    log_upstream_failure(state, request_host, path_and_query, addr, &error);
                    report_edge_failure(state, request_host, addr);
                    last_error = Some(error);
                    continue;
                }
            };
            return match send_once_with_tcp(
                state,
                upstream_scheme,
                request_host,
                None,
                ech_config.clone(),
                addr,
                tcp,
                method.clone(),
                headers.clone(),
                body.clone(),
                path_and_query,
            )
            .await
            {
                Ok(response) => Ok(finish_upstream_success(
                    state,
                    request_host,
                    upstream_port,
                    path_and_query,
                    addr,
                    response,
                )
                .await),
                Err(error) => {
                    log_upstream_failure(state, request_host, path_and_query, addr, &error);
                    report_edge_failure(state, request_host, addr);
                    Err(error)
                }
            };
        }
        return Err(last_error.unwrap_or_else(|| {
            anyhow::anyhow!("{request_host} 没有可用的上游地址")
        }));
    }

    // 幂等请求可以安全地重试。存在优选的固定赢家时不要和回退地址竞速，
    // 先尝试赢家；只有赢家失败后才进入同地址族回退。
    if upstream.addrs.len() >= 2 && !upstream.edge_pinned {
        let first = upstream.addrs[0];
        let second = upstream.addrs[1];
        match race_tcp_connect(first, second).await {
            Some((addr, tcp)) => {
                log_upstream_attempt(
                    state,
                    request_host,
                    path_and_query,
                    upstream_scheme,
                    &upstream,
                    addr,
                    true,
                );
                attempted.push(addr);
                match send_once_with_tcp(
                    state,
                    upstream_scheme,
                    request_host,
                    None,
                    ech_config.clone(),
                    addr,
                    tcp,
                    method.clone(),
                    headers.clone(),
                    body.clone(),
                    path_and_query,
                )
                .await
                {
                    Ok(response) => {
                        return Ok(finish_upstream_success(
                            state,
                            request_host,
                            upstream_port,
                            path_and_query,
                            addr,
                            response,
                        )
                        .await);
                    }
                    Err(error) => {
                        log_upstream_failure(state, request_host, path_and_query, addr, &error);
                        report_edge_failure(state, request_host, addr);
                        last_error = Some(error);
                    }
                }
            }
            None => {
                // 两个地址都连不上，跳过它们（避免重复等待超时），继续尝试其余地址。
                attempted.push(first);
                attempted.push(second);
            }
        }
    }

    for addr in upstream.addrs.iter().copied() {
        if attempted.contains(&addr) {
            continue;
        }
        log_upstream_attempt(
            state,
            request_host,
            path_and_query,
            upstream_scheme,
            &upstream,
            addr,
            false,
        );
        match send_once(
            state,
            upstream_scheme,
            request_host,
            None,
            ech_config.clone(),
            addr,
            method.clone(),
            headers.clone(),
            body.clone(),
            path_and_query,
        )
        .await
        {
            Ok(response) => {
                return Ok(finish_upstream_success(
                    state,
                    request_host,
                    upstream_port,
                    path_and_query,
                    addr,
                    response,
                )
                .await);
            }
            Err(error) => {
                log_upstream_failure(state, request_host, path_and_query, addr, &error);
                report_edge_failure(state, request_host, addr);
                last_error = Some(error);
            }
        }
    }

    Err(last_error
        .unwrap_or_else(|| anyhow::anyhow!("{request_host} 所有上游地址都连接失败")))
}

fn is_idempotent_method(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE)
}

fn log_upstream_attempt(
    state: &AppState,
    request_host: &str,
    path_and_query: &str,
    upstream_scheme: &str,
    upstream: &ResolvedUpstream,
    addr: SocketAddr,
    raced: bool,
) {
    log_upstream_debug(
        state,
        request_host,
        path_and_query,
        &format!(
            "attempt addr={addr} scheme={upstream_scheme} ech={} edge_node={}{}",
            if upstream.ech_config.is_some() {
                "yes"
            } else {
                "no"
            },
            state
                .config
                .edge_node_override()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or("-"),
            if raced { " (tcp race)" } else { "" }
        ),
    );
}

fn log_upstream_failure(
    state: &AppState,
    request_host: &str,
    path_and_query: &str,
    addr: SocketAddr,
    error: &anyhow::Error,
) {
    log_upstream_debug(
        state,
        request_host,
        path_and_query,
        &format!("failure addr={addr} error={error:#}"),
    );
    eprintln!("ech upstream attempt failed for {request_host} via {addr}: {error:#}");
}

async fn finish_upstream_success(
    state: &AppState,
    request_host: &str,
    upstream_port: u16,
    path_and_query: &str,
    addr: SocketAddr,
    response: UpstreamResponse,
) -> UpstreamResponse {
    remember_successful_upstream(state, request_host, upstream_port, addr).await;
    let status = response.response.status();
    let cf_ray = response
        .response
        .headers()
        .get("cf-ray")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("-");
    let content_type = response
        .response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("-");
    log_upstream_debug(
        state,
        request_host,
        path_and_query,
        &format!(
            "success addr={addr} protocol={} status={} cf-ray={} content-type={}",
            response.negotiated_protocol, status, cf_ray, content_type
        ),
    );
    if let Some(detail) = describe_cf_challenge(status, response.response.headers()) {
        let message = format!(
            "cf challenge detected: {detail} status={status} cf-ray={cf_ray} content-type={content_type}"
        );
        log_upstream_debug(state, request_host, path_and_query, &message);
        eprintln!(
            "upstream {request_host} {message}（上游 #26：若浏览器卡在验证循环，请附 operations.log 中这一行）"
        );
    }
    response
}

async fn send_once(
    state: &AppState,
    upstream_scheme: &str,
    request_host: &str,
    outer_sni: Option<&str>,
    ech_config: Option<EchConfig>,
    addr: SocketAddr,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
    path_and_query: &str,
) -> Result<UpstreamResponse> {
    let tcp = connect_tcp(addr).await?;
    send_once_with_tcp(
        state,
        upstream_scheme,
        request_host,
        outer_sni,
        ech_config,
        addr,
        tcp,
        method,
        headers,
        body,
        path_and_query,
    )
    .await
}

/// 在一条已建立（或竞速胜出）的 TCP 连接上完成上游请求。
async fn send_once_with_tcp(
    state: &AppState,
    upstream_scheme: &str,
    request_host: &str,
    outer_sni: Option<&str>,
    ech_config: Option<EchConfig>,
    addr: SocketAddr,
    tcp: tokio::net::TcpStream,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
    path_and_query: &str,
) -> Result<UpstreamResponse> {
    if upstream_scheme.eq_ignore_ascii_case("http") {
        let request =
            build_upstream_request(request_host, method, headers, body, path_and_query)?;
        return Ok(UpstreamResponse {
            response: send_over_io(TokioIo::new(tcp), request).await?,
            negotiated_protocol: "http/1.1",
        });
    }

    let pool_key = H2PoolKey {
        host: request_host.to_ascii_lowercase(),
        addr,
    };

    if let Some(mut sender) = get_pooled_h2_sender(state, &pool_key).await {
        if sender.ready().await.is_ok() {
            let request = build_upstream_request(
                request_host,
                method.clone(),
                headers.clone(),
                body.clone(),
                path_and_query,
            )?;
            match sender.send_request(request).await {
                Ok(response) => {
                    return Ok(UpstreamResponse {
                        response,
                        negotiated_protocol: "h2",
                    });
                }
                Err(error) => {
                    remove_h2_sender(state, &pool_key).await;
                    return Err(error).context("failed to contact upstream over pooled HTTP/2");
                }
            }
        } else {
            remove_h2_sender(state, &pool_key).await;
        }
    }

    let tls_stream = connect_tls(state, request_host, outer_sni, ech_config, tcp, addr).await?;
    let negotiated_h2 = tls_stream.get_ref().1.alpn_protocol() == Some(b"h2");
    let request = build_upstream_request(request_host, method, headers, body, path_and_query)?;

    if negotiated_h2 {
        let mut builder = client_http2::Builder::new(TokioExecutor::new());
        builder.adaptive_window(true);
        let (mut sender, connection) = builder
            .handshake(TokioIo::new(tls_stream))
            .await
            .context("failed to initialize upstream HTTP/2 client")?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let response = sender
            .send_request(request)
            .await
            .context("failed to contact upstream")?;
        store_h2_sender(state, pool_key, sender).await;
        return Ok(UpstreamResponse {
            response,
            negotiated_protocol: "h2",
        });
    }

    Ok(UpstreamResponse {
        response: send_over_io(TokioIo::new(tls_stream), request).await?,
        negotiated_protocol: "http/1.1",
    })
}

async fn get_pooled_h2_sender(
    state: &AppState,
    key: &H2PoolKey,
) -> Option<client_http2::SendRequest<Full<Bytes>>> {
    let pool = state.upstream_h2_pool.read().await;
    pool.get(key).cloned()
}

async fn store_h2_sender(
    state: &AppState,
    key: H2PoolKey,
    sender: client_http2::SendRequest<Full<Bytes>>,
) {
    let mut pool = state.upstream_h2_pool.write().await;
    pool.insert(key, sender);
}

async fn remove_h2_sender(state: &AppState, key: &H2PoolKey) {
    let mut pool = state.upstream_h2_pool.write().await;
    pool.remove(key);
}

fn build_upstream_request(
    request_host: &str,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
    path_and_query: &str,
) -> Result<Request<Full<Bytes>>> {
    let mut builder = Request::builder().method(method).uri(path_and_query);
    for (name, value) in headers.iter() {
        if should_skip_request_header(name.as_str()) {
            continue;
        }
        builder = builder.header(name, value);
    }
    builder = builder.header(HOST, request_host);
    builder
        .body(Full::new(body))
        .context("failed to build upstream request")
}

async fn send_over_io<T>(
    io: TokioIo<T>,
    request: Request<Full<Bytes>>,
) -> Result<Response<Incoming>>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, connection) = client_http1::handshake(io)
        .await
        .context("failed to initialize upstream HTTP/1.1 client")?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    sender
        .send_request(request)
        .await
        .context("failed to contact upstream")
}

async fn connect_tls(
    state: &AppState,
    request_host: &str,
    outer_sni: Option<&str>,
    ech_config: Option<EchConfig>,
    tcp: tokio::net::TcpStream,
    addr: SocketAddr,
) -> Result<TlsStream<tokio::net::TcpStream>> {
    let connector = if let Some(ech_config) = ech_config {
        let provider = aws_lc_rs::default_provider();
        let mut tls_config = ClientConfig::builder_with_provider(provider.into())
            .with_ech(EchMode::Enable(ech_config))
            .context("failed to configure upstream ECH mode")?
            .with_root_certificates(state.upstream_roots.clone())
            .with_no_client_auth();
        tls_config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        TlsConnector::from(Arc::new(tls_config))
    } else {
        state.upstream_tls_connector.clone()
    };

    let server_name = ServerName::try_from(outer_sni.unwrap_or(request_host).to_string())
        .context("failed to construct upstream SNI name")?;
    connector
        .connect(server_name, tcp)
        .await
        .with_context(|| format!("failed TLS handshake with upstream {addr}"))
}

/// 对两个候选地址做 TCP 连接竞速：谁先连上就返回谁，另一个连接在返回时被丢弃。
/// 只竞速到 TCP 握手为止；TLS 与 HTTP 请求仍基于胜出连接只走一次。
async fn race_tcp_connect(
    first: SocketAddr,
    second: SocketAddr,
) -> Option<(SocketAddr, tokio::net::TcpStream)> {
    let first_future = connect_tcp(first);
    let second_future = connect_tcp(second);
    tokio::pin!(first_future);
    tokio::pin!(second_future);
    let mut first_done = false;
    let mut second_done = false;
    loop {
        tokio::select! {
            result = &mut first_future, if !first_done => {
                first_done = true;
                if let Ok(stream) = result {
                    return Some((first, stream));
                }
            }
            result = &mut second_future, if !second_done => {
                second_done = true;
                if let Ok(stream) = result {
                    return Some((second, stream));
                }
            }
            else => return None,
        }
    }
}

async fn connect_tcp(addr: SocketAddr) -> Result<tokio::net::TcpStream> {
    let stream = tokio::time::timeout(
        UPSTREAM_CONNECT_TIMEOUT,
        tokio::net::TcpStream::connect(addr),
    )
    .await
    .with_context(|| format!("timed out connecting upstream {addr}"))?
    .with_context(|| format!("failed to connect upstream {addr}"))?;
    stream
        .set_nodelay(true)
        .with_context(|| format!("failed to enable TCP_NODELAY for upstream {addr}"))?;
    Ok(stream)
}

const EDGE_REFRESH_COOLDOWN: Duration = Duration::from_secs(60);
const EDGE_PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const EDGE_PROBE_TOTAL_TIMEOUT: Duration = Duration::from_secs(4);

fn edge_probe_host(config: &AppConfig) -> Option<String> {
    let configured = config.server_common_name.trim().to_ascii_lowercase();
    if !configured.is_empty() && config.matches_proxy_host(&configured) {
        return Some(configured);
    }
    if config.matches_proxy_host("linux.do") {
        return Some("linux.do".to_string());
    }
    config
        .proxy_domains
        .iter()
        .map(|domain| domain.trim().trim_start_matches("*.").to_ascii_lowercase())
        .find(|domain| !domain.is_empty())
}

fn spawn_edge_refresh(state: &Arc<AppState>, force: bool) {
    if !state.config.edge_pool || state.config.edge_node_override().is_some() {
        return;
    }
    if state.edge_refresh_running.swap(true, Ordering::SeqCst) {
        return;
    }
    if !state.edge_pool.begin_refresh(EDGE_REFRESH_COOLDOWN, force) {
        state.edge_refresh_running.store(false, Ordering::SeqCst);
        return;
    }

    let state = Arc::clone(state);
    tokio::spawn(async move {
        let result = refresh_edge_pool(&state).await;
        match result {
            Ok(Some(winner)) => {
                let message = format!(
                    "edge winner {} family={} source={:?} latency={}ms",
                    winner.ip,
                    if winner.ip.is_ipv6() { "ipv6" } else { "ipv4" },
                    winner.source,
                    winner.latency.as_millis()
                );
                let _ = runtime_log::append(&state.paths, "INFO", "edge", &message);
                let edge_state = state::EdgeRuntimeState {
                    ip: winner.ip.to_string(),
                    family: if winner.ip.is_ipv6() {
                        "ipv6".to_string()
                    } else {
                        "ipv4".to_string()
                    },
                    source: winner.source.as_str().to_string(),
                    latency_ms: winner.latency.as_millis() as u64,
                    probe_host: winner.probe_host.clone(),
                    updated_at: unix_timestamp_secs(),
                };
                let _ = state::write_edge_state(&state.paths, &edge_state);
                state.edge_pool.set_winner(winner);
            }
            Ok(None) => {
                let _ = runtime_log::append(
                    &state.paths,
                    "WARN",
                    "edge",
                    "edge selection finished without a verified candidate; falling back to DoH addresses",
                );
            }
            Err(error) => {
                let message = format!("edge selection failed: {error:#}");
                let _ = runtime_log::append(&state.paths, "WARN", "edge", &message);
                eprintln!("{message}");
            }
        }
        state.edge_refresh_running.store(false, Ordering::SeqCst);
    });
}

fn report_edge_failure(state: &Arc<AppState>, request_host: &str, addr: SocketAddr) {
    if !state.config.matches_proxy_host(request_host) {
        return;
    }
    if state.edge_pool.note_failure(addr.ip()) {
        spawn_edge_refresh(state, true);
    }
}

fn unix_timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

async fn refresh_edge_pool(state: &Arc<AppState>) -> Result<Option<EdgeWinner>> {
    let probe_host = edge_probe_host(&state.config)
        .ok_or_else(|| anyhow::anyhow!("没有可用于边缘探测的接管域名"))?;
    let upstream_url = reqwest::Url::parse(&state.config.upstream)
        .with_context(|| format!("failed to parse upstream URL {}", state.config.upstream))?;
    if !upstream_url.scheme().eq_ignore_ascii_case("https") {
        anyhow::bail!("边缘优选只支持 HTTPS 上游");
    }
    let port = upstream_url
        .port_or_known_default()
        .ok_or_else(|| anyhow::anyhow!("upstream URL is missing port"))?;

    let base = resolve_upstream_base(state, &probe_host, port, true).await?;
    let ech_config = base
        .ech_config
        .clone()
        .ok_or_else(|| anyhow::anyhow!("{probe_host} 没有可用的 ECH 配置"))?;

    let mut candidates = custom_edge_candidates(state, port).await;
    for addr in &base.addrs {
        if edge::is_cloudflare_ip(addr.ip()) {
            candidates.push(Candidate {
                ip: addr.ip(),
                source: CandidateSource::Own,
            });
        }
    }
    candidates.extend(vendor_edge_candidates(port).await);

    let prefer_ipv6 = state
        .edge_pool
        .family_affinity()
        .unwrap_or(state.config.managed_prefer_ipv6);
    let (v4_samples, v6_samples) = if prefer_ipv6 { (10, 10) } else { (16, 6) };
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    for ip in edge::sample_cloudflare_ips(seed, v4_samples, v6_samples) {
        candidates.push(Candidate {
            ip,
            source: CandidateSource::Sampled,
        });
    }

    let mut candidates = edge::deduplicate_candidates(candidates, edge::MAX_CANDIDATES);
    if candidates.is_empty() {
        anyhow::bail!("没有可用于边缘优选的候选地址");
    }
    edge::sort_for_family(&mut candidates, prefer_ipv6);

    let successes = probe_edge_candidates(state, &probe_host, port, &ech_config, candidates).await;
    let Some(chosen) = edge::choose_winner(
        successes,
        state.edge_pool.family_affinity(),
        state.config.managed_prefer_ipv6,
    ) else {
        return Ok(None);
    };

    Ok(Some(EdgeWinner {
        ip: chosen.candidate.ip,
        probe_host,
        source: chosen.candidate.source,
        latency: chosen.latency,
        selected_at: Instant::now(),
    }))
}

async fn custom_edge_candidates(state: &AppState, port: u16) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    for raw in &state.config.edge_candidates {
        let value = raw.trim();
        if value.is_empty() {
            continue;
        }
        let ips = if let Ok(ip) = value.parse::<IpAddr>() {
            vec![ip]
        } else {
            resolve_system_ips(value, port).await
        };
        for ip in ips {
            if edge::is_cloudflare_ip(ip) {
                candidates.push(Candidate {
                    ip,
                    source: CandidateSource::Custom,
                });
            }
        }
    }
    candidates
}

async fn vendor_edge_candidates(port: u16) -> Vec<Candidate> {
    let domains = VENDOR_DOMAINS
        .iter()
        .map(|domain| (*domain).to_string())
        .collect::<Vec<_>>();
    resolve_system_ips_many(&domains, port)
        .await
        .into_iter()
        .filter(|ip| edge::is_cloudflare_ip(*ip))
        .map(|ip| Candidate {
            ip,
            source: CandidateSource::Vendor,
        })
        .collect()
}

async fn resolve_system_ips(host: &str, port: u16) -> Vec<IpAddr> {
    let lookup = tokio::net::lookup_host((host, port));
    match tokio::time::timeout(Duration::from_secs(2), lookup).await {
        Ok(Ok(addresses)) => addresses.map(|address| address.ip()).collect(),
        _ => Vec::new(),
    }
}

async fn resolve_system_ips_many(domains: &[String], port: u16) -> Vec<IpAddr> {
    let mut set = tokio::task::JoinSet::new();
    for domain in domains {
        let domain = domain.clone();
        set.spawn(async move { resolve_system_ips(&domain, port).await });
    }

    let mut addresses = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        match tokio::time::timeout_at(deadline, set.join_next()).await {
            Ok(Some(Ok(ips))) => addresses.extend(ips),
            Ok(Some(Err(_))) => {}
            Ok(None) => break,
            Err(_) => {
                set.abort_all();
                break;
            }
        }
    }
    addresses
}

async fn probe_edge_candidates(
    state: &Arc<AppState>,
    probe_host: &str,
    port: u16,
    ech_config: &EchConfig,
    candidates: Vec<Candidate>,
) -> Vec<ProbeSuccess> {
    let mut set = tokio::task::JoinSet::new();
    for candidate in candidates {
        let state = Arc::clone(state);
        let probe_host = probe_host.to_string();
        let ech_config = (*ech_config).clone();
        set.spawn(async move {
            let started = Instant::now();
            let result = tokio::time::timeout(
                EDGE_PROBE_TIMEOUT,
                probe_edge_candidate(state.as_ref(), &probe_host, port, candidate.ip, ech_config),
            )
            .await;
            match result {
                Ok(Ok(())) => Some(ProbeSuccess {
                    candidate,
                    latency: started.elapsed(),
                }),
                _ => None,
            }
        });
    }

    let mut successes = Vec::new();
    let deadline = tokio::time::Instant::now() + EDGE_PROBE_TOTAL_TIMEOUT;
    loop {
        match tokio::time::timeout_at(deadline, set.join_next()).await {
            Ok(Some(Ok(Some(success)))) => successes.push(success),
            Ok(Some(Ok(None))) => {}
            Ok(Some(Err(_))) => {}
            Ok(None) => break,
            Err(_) => {
                set.abort_all();
                break;
            }
        }
    }
    successes
}

async fn probe_edge_candidate(
    state: &AppState,
    probe_host: &str,
    port: u16,
    ip: IpAddr,
    ech_config: EchConfig,
) -> Result<()> {
    let tcp = connect_tcp(SocketAddr::new(ip, port)).await?;

    let provider = aws_lc_rs::default_provider();
    let mut tls_config = ClientConfig::builder_with_provider(provider.into())
        .with_ech(EchMode::Enable(ech_config))
        .context("failed to configure edge probe ECH mode")?
        .with_root_certificates(state.upstream_roots.clone())
        .with_no_client_auth();
    tls_config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let connector = TlsConnector::from(Arc::new(tls_config));
    let server_name = ServerName::try_from(probe_host.to_string())
        .context("failed to construct edge probe SNI")?;
    let tls_stream = connector
        .connect(server_name, tcp)
        .await
        .with_context(|| format!("failed edge probe TLS handshake with {ip}"))?;

    let request = Request::builder()
        .method(Method::GET)
        .uri("/cdn-cgi/trace")
        .header(HOST, probe_host)
        .body(Full::new(Bytes::new()))
        .context("failed to build edge trace request")?;
    let response = send_over_io(TokioIo::new(tls_stream), request)
        .await
        .context("failed to send edge trace request")?;
    if !response.status().is_success() {
        anyhow::bail!("edge trace returned HTTP {}", response.status());
    }
    let body = response
        .into_body()
        .collect()
        .await
        .context("failed to read edge trace response")?
        .to_bytes();
    let body = String::from_utf8_lossy(&body);
    if !edge::trace_matches(&body, probe_host) {
        anyhow::bail!("edge trace did not report h={probe_host}");
    }
    Ok(())
}

async fn resolve_upstream(
    state: &AppState,
    host: &str,
    port: u16,
    use_tls: bool,
) -> Result<ResolvedUpstream> {
    let mut upstream = resolve_upstream_base(state, host, port, use_tls).await?;
    apply_edge_winner(state, host, port, &mut upstream);
    Ok(upstream)
}

async fn resolve_upstream_base(
    state: &AppState,
    host: &str,
    port: u16,
    use_tls: bool,
) -> Result<ResolvedUpstream> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(ResolvedUpstream {
            addrs: vec![SocketAddr::new(ip, port)],
            ech_config: None,
            allow_plain_sni: true,
            edge_eligible: false,
            edge_pinned: false,
        });
    }

    let override_host = state.config.find_dns_host_override(host).map(str::to_owned);
    let edge_override = state
        .config
        .edge_node_override()
        .map(parse_dns_host_override)
        .transpose()?;
    let has_edge_override = edge_override.is_some();
    let cache_key = ResolveCacheKey {
        host: host.to_ascii_lowercase(),
        port,
    };
    if let Some(cached) = read_cached_upstream(state, &cache_key).await {
        let mut cached = cached;
        prioritize_preferred_upstream(state, &cache_key, &mut cached.addrs).await;
        log_upstream_debug(
            state,
            host,
            "/",
            &format!(
                "resolve cache-hit addrs={} ech={}",
                format_socket_addrs(&cached.addrs),
                if cached.ech_config.is_some() {
                    "yes"
                } else {
                    "no"
                }
            ),
        );
        return Ok(cached);
    }

    let override_target = override_host
        .as_deref()
        .map(parse_dns_host_override)
        .transpose()?;

    if !use_tls {
        let (ips, _ttl) = if let Some(edge_override) = edge_override.clone() {
            match edge_override {
                DnsHostOverride::Addresses(ips) => (ips, None),
                DnsHostOverride::Alias(alias) => doh_lookup_ip_addrs(state, &alias).await?,
            }
        } else if let Some(override_target) = override_target.as_ref() {
            match override_target {
                DnsHostOverride::Addresses(ips) => (ips.clone(), None),
                DnsHostOverride::Alias(alias) => doh_lookup_ip_addrs(state, alias).await?,
            }
        } else {
            doh_lookup_ip_addrs(state, host).await?
        };
        if ips.is_empty() {
            anyhow::bail!("upstream host {host} resolved to no addresses");
        }
        let addrs = ips
            .into_iter()
            .map(|ip| SocketAddr::new(ip, port))
            .collect::<Vec<_>>();
        return Ok(ResolvedUpstream {
            addrs,
            ech_config: None,
            allow_plain_sni: true,
            edge_eligible: false,
            edge_pinned: false,
        });
    }

    if let Some(DnsHostOverride::Addresses(ips)) = override_target.as_ref() {
        let upstream = ResolvedUpstream {
            addrs: ips
                .iter()
                .copied()
                .map(|ip| SocketAddr::new(ip, port))
                .collect::<Vec<_>>(),
            ech_config: None,
            allow_plain_sni: true,
            edge_eligible: false,
            edge_pinned: false,
        };
        write_cached_upstream(
            state,
            cache_key,
            upstream.clone(),
            FALLBACK_RESOLVE_CACHE_TTL,
        )
        .await;
        return Ok(upstream);
    }

    let binding_host = override_target
        .as_ref()
        .and_then(|target| match target {
            DnsHostOverride::Alias(host) => Some(host.as_str()),
            DnsHostOverride::Addresses(_) => None,
        })
        .unwrap_or(host);

    let (binding, binding_ttl) = resolve_https_binding(state, binding_host).await?;
    let target_host = binding
        .target_name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| binding_host.to_string());

    let public_name = binding
        .ech_public_name
        .as_ref()
        .filter(|name| *name != &target_host)
        .cloned();
    let public_lookup = async {
        if let Some(public_name) = public_name.as_deref() {
            return doh_lookup_ip_addrs(state, public_name).await;
        }
        Ok((Vec::new(), None))
    };
    let ((mut ips, addr_ttl), (extra_ips, extra_ttl)) = if let Some(edge_override) = edge_override {
        let override_lookup = async {
            match edge_override {
                DnsHostOverride::Addresses(ips) => Ok((ips, None)),
                DnsHostOverride::Alias(alias) => doh_lookup_ip_addrs(state, &alias).await,
            }
        };
        tokio::try_join!(override_lookup, public_lookup)?
    } else {
        tokio::try_join!(doh_lookup_ip_addrs(state, &target_host), public_lookup)?
    };
    if !has_edge_override {
        ips.extend(extra_ips);
    }

    if ips.is_empty() {
        anyhow::bail!("upstream host {target_host} resolved to no addresses");
    }

    let mut ordered_ips = Vec::with_capacity(ips.len());
    for ip in ips.drain(..) {
        if !ordered_ips.contains(&ip) {
            ordered_ips.push(ip);
        }
    }
    let ips = ordered_ips;

    let ech_config = if let Some(ech_bytes) = binding.ech_config_list {
        match EchConfig::new(
            EchConfigListBytes::from(ech_bytes),
            aws_lc_rs::hpke::ALL_SUPPORTED_SUITES,
        ) {
            Ok(config) => Some(config),
            Err(error) => {
                eprintln!("failed to build ECH config for {host}: {error}");
                None
            }
        }
    } else {
        None
    };

    let addrs = ips
        .into_iter()
        .map(|ip| SocketAddr::new(ip, port))
        .collect::<Vec<_>>();
    let upstream = ResolvedUpstream {
        addrs,
        ech_config,
        allow_plain_sni: false,
        edge_eligible: override_target.is_none() && !has_edge_override,
        edge_pinned: false,
    };
    let resolve_ttl = min_duration_options(binding_ttl, min_duration_options(addr_ttl, extra_ttl))
        .unwrap_or(FALLBACK_RESOLVE_CACHE_TTL);
    write_cached_upstream(state, cache_key.clone(), upstream.clone(), resolve_ttl).await;

    let mut upstream = upstream;
    prioritize_preferred_upstream(state, &cache_key, &mut upstream.addrs).await;
    log_upstream_debug(
        state,
        host,
        "/",
        &format!(
            "resolve binding_host={binding_host} target_host={target_host} addrs={} ech={} edge_node={}",
            format_socket_addrs(&upstream.addrs),
            if upstream.ech_config.is_some() {
                "yes"
            } else {
                "no"
            },
            state
                .config
                .edge_node_override()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or("-")
        ),
    );
    Ok(upstream)
}

fn apply_edge_winner(
    state: &AppState,
    host: &str,
    port: u16,
    upstream: &mut ResolvedUpstream,
) {
    if !upstream.edge_eligible || !state.config.matches_proxy_host(host) {
        return;
    }
    // 只给真正解析到 Cloudflare 网段的域名套用共享赢家，避免把用户自行
    // 接入的其他域名强行送到 Cloudflare 边缘。
    if !upstream
        .addrs
        .iter()
        .any(|addr| edge::is_cloudflare_ip(addr.ip()))
    {
        return;
    }
    let Some(winner) = state.edge_pool.winner() else {
        return;
    };

    let winner_family = winner.ip.is_ipv6();
    let winner_addr = SocketAddr::new(winner.ip, port);
    let mut addrs = vec![winner_addr];
    for addr in &upstream.addrs {
        if addr.ip().is_ipv6() == winner_family && !addrs.contains(addr) {
            addrs.push(*addr);
        }
    }
    upstream.addrs = addrs;
    upstream.edge_pinned = true;
}

async fn resolve_https_binding(
    state: &AppState,
    host: &str,
) -> Result<(HttpsServiceBinding, Option<Duration>)> {
    let (mut bindings, ttl) = doh_lookup_https_bindings(state, host).await?;
    bindings.sort_by_key(|binding| binding.priority);
    Ok((bindings.into_iter().next().unwrap_or_default(), ttl))
}

async fn doh_lookup_ip_addrs(
    state: &AppState,
    host: &str,
) -> Result<(Vec<IpAddr>, Option<Duration>)> {
    let mut addrs = Vec::new();

    let (ipv4_answers, ipv6_answers) =
        tokio::try_join!(doh_query(state, host, "A"), doh_query(state, host, "AAAA"))?;

    if state.config.managed_prefer_ipv6 {
        for answer in &ipv6_answers {
            if answer.record_type == 28
                && let Ok(ip) = answer.data.parse::<std::net::Ipv6Addr>()
            {
                addrs.push(IpAddr::V6(ip));
            }
        }
        for answer in &ipv4_answers {
            if answer.record_type == 1
                && let Ok(ip) = answer.data.parse::<std::net::Ipv4Addr>()
            {
                addrs.push(IpAddr::V4(ip));
            }
        }
    } else {
        for answer in &ipv4_answers {
            if answer.record_type == 1
                && let Ok(ip) = answer.data.parse::<std::net::Ipv4Addr>()
            {
                addrs.push(IpAddr::V4(ip));
            }
        }
        for answer in &ipv6_answers {
            if answer.record_type == 28
                && let Ok(ip) = answer.data.parse::<std::net::Ipv6Addr>()
            {
                addrs.push(IpAddr::V6(ip));
            }
        }
    }

    let ttl = min_duration_options(
        min_ttl_duration(&ipv6_answers),
        min_ttl_duration(&ipv4_answers),
    );

    Ok((addrs, ttl))
}

async fn doh_lookup_https_bindings(
    state: &AppState,
    host: &str,
) -> Result<(Vec<HttpsServiceBinding>, Option<Duration>)> {
    let mut bindings = Vec::new();

    let answers = doh_query(state, host, "HTTPS").await?;
    for answer in answers.iter() {
        if answer.record_type != 65 {
            continue;
        }

        match parse_https_answer(&answer.data) {
            Ok(binding) => bindings.push(binding),
            Err(error) => eprintln!("failed to parse HTTPS RR for {host}: {error:#}"),
        }
    }

    Ok((bindings, min_ttl_duration(&answers)))
}

async fn doh_query(state: &AppState, host: &str, record_type: &str) -> Result<Vec<DohAnswer>> {
    let cache_key = DohCacheKey {
        host: host.to_ascii_lowercase(),
        record_type: record_type.to_string(),
    };
    if let Some(cached) = read_cached_doh_answers(state, &cache_key).await {
        return Ok(cached);
    }

    // 并发去重：同一 (host, record_type) 的查询在同一把异步锁上串行化，
    // 后来的请求拿到锁后先复查缓存，避免重复打 DoH。
    let lock = {
        let mut inflight = state.doh_inflight.write().await;
        inflight
            .entry(cache_key.clone())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    };
    let result = {
        let _guard = lock.lock().await;
        match read_cached_doh_answers(state, &cache_key).await {
            Some(cached) => Ok(cached),
            None => doh_query_network(state, host, record_type, cache_key.clone()).await,
        }
    };
    {
        let mut inflight = state.doh_inflight.write().await;
        // 只剩 map 与当前变量两个引用时说明没有等待者，可以清理。
        if Arc::strong_count(&lock) == 2 {
            inflight.remove(&cache_key);
        }
    }
    result
}

async fn doh_query_network(
    state: &AppState,
    host: &str,
    record_type: &str,
    cache_key: DohCacheKey,
) -> Result<Vec<DohAnswer>> {
    if state.config.doh_endpoints.is_empty() {
        anyhow::bail!("DoH 不可用，请在配置中自行更换 DoH：未配置 DoH 端点");
    }

    let now = Instant::now();
    let cooldown_snapshot = state.doh_endpoint_cooldown.read().await.clone();
    let mut last_error = None;
    for endpoint in &state.config.doh_endpoints {
        if cooldown_snapshot
            .get(endpoint)
            .is_some_and(|until| *until > now)
        {
            eprintln!(
                "DoH query {record_type} {host} skipping {endpoint} (failed recently, cooling down)"
            );
            last_error = Some(anyhow::anyhow!(
                "DoH 不可用，请在配置中自行更换 DoH：{endpoint}: 最近查询失败，{} 秒内暂时跳过",
                DOH_ENDPOINT_COOLDOWN.as_secs()
            ));
            continue;
        }
        match doh_query_once(&state.doh_client, endpoint, host, record_type).await {
            Ok(answers) => {
                state.doh_endpoint_cooldown.write().await.remove(endpoint);
                write_cached_doh_answers(state, cache_key, answers.clone()).await;
                return Ok(answers);
            }
            Err(error) => {
                eprintln!("DoH query {record_type} {host} via {endpoint} failed: {error:#}");
                state
                    .doh_endpoint_cooldown
                    .write()
                    .await
                    .insert(endpoint.clone(), Instant::now() + DOH_ENDPOINT_COOLDOWN);
                last_error = Some(anyhow::anyhow!(
                    "DoH 不可用，请在配置中自行更换 DoH：{endpoint}: {error:#}"
                ));
            }
        }
    }

    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("DoH 不可用：所有 DoH 端点都失败了")))
}

async fn read_cached_upstream(state: &AppState, key: &ResolveCacheKey) -> Option<ResolvedUpstream> {
    let cache = state.resolve_cache.read().await;
    cache.get(key).and_then(|entry| {
        if Instant::now() < entry.expires_at {
            Some(entry.upstream.clone())
        } else {
            None
        }
    })
}

async fn prioritize_preferred_upstream(
    state: &AppState,
    key: &ResolveCacheKey,
    addrs: &mut Vec<SocketAddr>,
) {
    let preferred = {
        let preferred = state.preferred_upstream_addr.read().await;
        preferred.get(key).copied()
    };

    if let Some(preferred) = preferred
        && let Some(index) = addrs.iter().position(|addr| *addr == preferred)
        && index > 0
    {
        addrs.swap(0, index);
    }
}

async fn remember_successful_upstream(state: &AppState, host: &str, port: u16, addr: SocketAddr) {
    let key = ResolveCacheKey {
        host: host.to_ascii_lowercase(),
        port,
    };
    let mut preferred = state.preferred_upstream_addr.write().await;
    preferred.insert(key, addr);
}

async fn write_cached_upstream(
    state: &AppState,
    key: ResolveCacheKey,
    upstream: ResolvedUpstream,
    ttl: Duration,
) {
    if ttl.is_zero() {
        return;
    }
    let mut cache = state.resolve_cache.write().await;
    let now = Instant::now();
    cache.retain(|_, entry| now < entry.expires_at);
    cache.insert(
        key,
        CachedResolvedUpstream {
            upstream,
            expires_at: now + ttl,
        },
    );
    if cache.len() > RESOLVE_CACHE_MAX_ENTRIES {
        let mut by_expiry: Vec<(ResolveCacheKey, Instant)> = cache
            .iter()
            .map(|(key, entry)| (key.clone(), entry.expires_at))
            .collect();
        by_expiry.sort_by_key(|(_, expires_at)| *expires_at);
        let remove_count = cache.len() - RESOLVE_CACHE_MAX_ENTRIES;
        for (key, _) in by_expiry.into_iter().take(remove_count) {
            cache.remove(&key);
        }
    }
}

async fn read_cached_doh_answers(state: &AppState, key: &DohCacheKey) -> Option<Vec<DohAnswer>> {
    let cache = state.doh_cache.read().await;
    cache.get(key).and_then(|entry| {
        if Instant::now() < entry.expires_at {
            Some(entry.answers.clone())
        } else {
            None
        }
    })
}

async fn write_cached_doh_answers(state: &AppState, key: DohCacheKey, answers: Vec<DohAnswer>) {
    let Some(ttl) = min_ttl_duration(&answers) else {
        return;
    };
    if ttl.is_zero() {
        return;
    }

    let mut cache = state.doh_cache.write().await;
    let now = Instant::now();
    cache.retain(|_, entry| now < entry.expires_at);
    cache.insert(
        key,
        CachedDohAnswers {
            answers,
            expires_at: now + ttl,
        },
    );
    if cache.len() > DOH_CACHE_MAX_ENTRIES {
        let mut by_expiry: Vec<(DohCacheKey, Instant)> = cache
            .iter()
            .map(|(key, entry)| (key.clone(), entry.expires_at))
            .collect();
        by_expiry.sort_by_key(|(_, expires_at)| *expires_at);
        let remove_count = cache.len() - DOH_CACHE_MAX_ENTRIES;
        for (key, _) in by_expiry.into_iter().take(remove_count) {
            cache.remove(&key);
        }
    }
}

async fn doh_query_once(
    client: &Client,
    endpoint: &str,
    host: &str,
    record_type: &str,
) -> Result<Vec<DohAnswer>> {
    let response = client
        .get(endpoint)
        .query(&[("name", host), ("type", record_type)])
        .header("accept", "application/dns-json")
        .send()
        .await
        .with_context(|| format!("failed DoH request to {endpoint}"))?;
    let status = response.status();
    if !status.is_success() {
        if matches!(status.as_u16(), 400 | 404 | 405) {
            if record_type.eq_ignore_ascii_case("HTTPS") {
                anyhow::bail!(
                    "DoH server {endpoint} returned HTTP {status} for a JSON DoH query; \
                     this endpoint may not support the DoH JSON API (application/dns-json) \
                     or HTTPS RR (needed for ECH)"
                );
            }
            anyhow::bail!(
                "DoH server {endpoint} returned HTTP {status} for a JSON DoH query; \
                 this endpoint may not support the DoH JSON API (application/dns-json)"
            );
        }
        anyhow::bail!("DoH server {endpoint} returned failure status: {status}");
    }

    let payload = response
        .text()
        .await
        .with_context(|| format!("failed to read DoH JSON payload from {endpoint}"))?;
    let payload: DohJsonResponse = serde_json::from_str(&payload)
        .with_context(|| format!("failed to decode DoH JSON from {endpoint}"))?;

    if payload.status.unwrap_or(0) != 0 {
        anyhow::bail!(
            "DoH query {record_type} {host} via {endpoint} returned status {}",
            payload.status.unwrap_or(0)
        );
    }

    Ok(payload.answers.unwrap_or_default())
}

/// 单条 DoH 探测结果（CLI `probe-doh` 使用）。
pub struct DohProbeResult {
    pub endpoint: String,
    pub a_ok: bool,
    pub a_detail: String,
    pub https_ok: bool,
    pub https_detail: String,
}

/// 对配置中的每个 DoH 端点做一次 A 和 HTTPS(65) 探测。
///
/// HTTPS RR 里的 `ech` 是 ECH 加速的前提（上游 #6）：如果端点不支持
/// DoH JSON API 或 HTTPS RR，这里能直接看出来，不用等页面访问失败才发现。
pub async fn probe_doh_endpoints(config: &AppConfig) -> Vec<DohProbeResult> {
    let client = match Client::builder()
        .connect_timeout(DOH_CONNECT_TIMEOUT)
        .timeout(DOH_REQUEST_TIMEOUT)
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            let detail = format!("failed to build probe client: {error}");
            return config
                .doh_endpoints
                .iter()
                .map(|endpoint| DohProbeResult {
                    endpoint: endpoint.clone(),
                    a_ok: false,
                    a_detail: detail.clone(),
                    https_ok: false,
                    https_detail: detail.clone(),
                })
                .collect();
        }
    };

    let mut results = Vec::with_capacity(config.doh_endpoints.len());
    for endpoint in &config.doh_endpoints {
        let a = probe_doh_once(&client, endpoint, "A").await;
        let https = probe_doh_once(&client, endpoint, "HTTPS").await;
        results.push(DohProbeResult {
            endpoint: endpoint.clone(),
            a_ok: a.is_ok(),
            a_detail: a.unwrap_or_else(|error| format!("ERR: {error}")),
            https_ok: https.is_ok(),
            https_detail: https.unwrap_or_else(|error| format!("ERR: {error}")),
        });
    }
    results
}

async fn probe_doh_once(
    client: &Client,
    endpoint: &str,
    record_type: &str,
) -> std::result::Result<String, String> {
    match doh_query_once(client, endpoint, "linux.do", record_type).await {
        Ok(answers) => Ok(format!("OK ({} answers)", answers.len())),
        Err(error) => Err(format!("{error:#}")),
    }
}

fn min_ttl_duration(answers: &[DohAnswer]) -> Option<Duration> {
    answers
        .iter()
        .filter_map(|answer| answer.ttl)
        .min()
        .map(|ttl| Duration::from_secs(ttl as u64))
}

fn min_duration_options(left: Option<Duration>, right: Option<Duration>) -> Option<Duration> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(left), None) => Some(left),
        (None, Some(right)) => Some(right),
        (None, None) => None,
    }
}

#[derive(Clone)]
enum DnsHostOverride {
    Alias(String),
    Addresses(Vec<IpAddr>),
}

fn parse_dns_host_override(raw: &str) -> Result<DnsHostOverride> {
    let value = raw.trim();
    if value.is_empty() {
        anyhow::bail!("dns_hosts override cannot be empty");
    }

    if let Some(alias) = value.strip_prefix("domain:") {
        let alias = alias.trim();
        if alias.is_empty() {
            anyhow::bail!("dns_hosts domain override cannot be empty");
        }
        return Ok(DnsHostOverride::Alias(alias.to_string()));
    }

    if let Ok(ip) = value.parse::<IpAddr>() {
        return Ok(DnsHostOverride::Addresses(vec![ip]));
    }

    Ok(DnsHostOverride::Alias(value.to_string()))
}

fn should_trace_upstream(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "cdn3.linux.do" | "linux.do"
    )
}

fn log_upstream_debug(state: &AppState, host: &str, path_and_query: &str, message: &str) {
    if !should_trace_upstream(host) {
        return;
    }

    let path = redact_log_path(path_and_query);
    let _ = runtime_log::append(
        &state.paths,
        "INFO",
        "proxy-upstream",
        &format!("host={host} path={path} {message}"),
    );
}

/// 日志里只保留路径，并隐藏看起来像一次性令牌的长片段。
///
/// 不能直接记录 request URI：注册/重置/附件/签名 URL 等参数可能带一次性令牌，
/// 而 README 又鼓励用户回传 operations.log。
fn redact_log_path(path_and_query: &str) -> String {
    let path = path_and_query.split('?').next().unwrap_or("/");
    let mut redacted = String::with_capacity(path.len());
    for (index, segment) in path.split('/').enumerate() {
        if index > 0 {
            redacted.push('/');
        }
        let token_chars = segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'~' | b'.' | b'%'));
        let token_like = (segment.len() >= 24 && token_chars)
            || (segment.len() >= 16
                && token_chars
                && segment.bytes().any(|byte| byte.is_ascii_digit()))
            || segment.len() >= 40;
        if token_like {
            redacted.push_str("[redacted]");
        } else {
            redacted.push_str(segment);
        }
    }

    const MAX_LOG_PATH_CHARS: usize = 160;
    if redacted.chars().count() > MAX_LOG_PATH_CHARS {
        let mut shortened = redacted.chars().take(MAX_LOG_PATH_CHARS).collect::<String>();
        shortened.push_str("...");
        shortened
    } else {
        redacted
    }
}

fn format_socket_addrs(addrs: &[SocketAddr]) -> String {
    addrs
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_https_answer(raw_rdata: &str) -> Result<HttpsServiceBinding> {
    let raw_rdata = raw_rdata.trim();
    let bytes = if raw_rdata.starts_with("\\#") {
        parse_dns_json_hex_rdata(raw_rdata)?
    } else {
        encode_https_answer_svc_params(raw_rdata)?
    };
    parse_https_answer_wire(&bytes)
}

fn parse_https_answer_wire(bytes: &[u8]) -> Result<HttpsServiceBinding> {
    if bytes.len() < 3 {
        anyhow::bail!("HTTPS RR data is too short");
    }

    let priority = u16::from_be_bytes([bytes[0], bytes[1]]);
    let (target_name, consumed) = parse_dns_name(&bytes[2..])?;
    let mut binding = HttpsServiceBinding {
        priority,
        ..Default::default()
    };
    if !target_name.is_empty() {
        binding.target_name = Some(target_name);
    }

    let mut offset = 2 + consumed;
    while offset < bytes.len() {
        if offset + 4 > bytes.len() {
            anyhow::bail!("truncated HTTPS RR service parameter header");
        }

        let key = u16::from_be_bytes([bytes[offset], bytes[offset + 1]]);
        let value_len = u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]) as usize;
        offset += 4;

        if offset + value_len > bytes.len() {
            anyhow::bail!("truncated HTTPS RR service parameter value");
        }

        let value = &bytes[offset..offset + value_len];
        offset += value_len;

        if key == 5 {
            let ech_config_list = parse_ech_config_param(value)?;
            binding.ech_public_name = parse_ech_public_name(&ech_config_list).ok();
            binding.ech_config_list = Some(ech_config_list);
        }
    }

    Ok(binding)
}

/// Translates the SVCB/HTTPS SvcParams presentation format (RFC 9460 §2.4),
/// e.g. `1 . alpn=h3,h2 ech=AEX+...`, into the wire format consumed by
/// [`parse_https_answer_wire`]. Some DoH servers return this presentation
/// format instead of the RFC 3597 `\# <length> <hex>` spelling.
fn encode_https_answer_svc_params(raw_rdata: &str) -> Result<Vec<u8>> {
    let mut tokens = raw_rdata.split_whitespace();

    let priority: u16 = tokens
        .next()
        .context("missing priority in HTTPS RR presentation format")?
        .parse()
        .context("invalid priority in HTTPS RR presentation format")?;
    let target_name = tokens
        .next()
        .context("missing target name in HTTPS RR presentation format")?;

    let mut wire = Vec::new();
    wire.extend_from_slice(&priority.to_be_bytes());
    wire.extend_from_slice(&encode_dns_name(target_name)?);

    for token in tokens {
        let (key_text, value) = match token.split_once('=') {
            Some((key, value)) => (key, Some(value)),
            None => (token, None),
        };
        let key = parse_svcb_param_key(key_text)?;
        let encoded = encode_svcb_param_value(key, value)?;
        if encoded.len() > u16::MAX as usize {
            anyhow::bail!("HTTPS RR service parameter {key} value is too long");
        }
        wire.extend_from_slice(&key.to_be_bytes());
        wire.extend_from_slice(&(encoded.len() as u16).to_be_bytes());
        wire.extend_from_slice(&encoded);
    }

    Ok(wire)
}

fn encode_dns_name(name: &str) -> Result<Vec<u8>> {
    if name.is_empty() || name == "." {
        return Ok(vec![0]);
    }

    let mut wire = Vec::new();
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() {
            anyhow::bail!("invalid empty label in HTTPS RR target name {name}");
        }
        let label = label.as_bytes();
        if label.len() > 63 {
            anyhow::bail!("HTTPS RR target label is longer than 63 bytes: {name}");
        }
        if wire.len() + 1 + label.len() > 255 {
            anyhow::bail!("HTTPS RR target name is longer than 255 bytes: {name}");
        }
        wire.push(label.len() as u8);
        wire.extend_from_slice(label);
    }
    wire.push(0);
    Ok(wire)
}

fn parse_svcb_param_key(key_text: &str) -> Result<u16> {
    match key_text {
        "mandatory" => Ok(0),
        "alpn" => Ok(1),
        "no-default-alpn" => Ok(2),
        "port" => Ok(3),
        "ipv4hint" => Ok(4),
        "ech" => Ok(5),
        "ipv6hint" => Ok(6),
        _ => key_text
            .strip_prefix("key")
            .and_then(|digits| digits.parse::<u16>().ok())
            .with_context(|| format!("unknown HTTPS RR service parameter key {key_text}")),
    }
}

fn encode_svcb_param_value(key: u16, value: Option<&str>) -> Result<Vec<u8>> {
    let Some(value) = value else {
        if key == 2 {
            return Ok(Vec::new()); // no-default-alpn carries no value
        }
        anyhow::bail!("HTTPS RR service parameter {key} requires a value");
    };

    let mut wire = Vec::new();
    match key {
        0 => {
            // mandatory: comma-separated SvcParam keys, each encoded as u16.
            for item in split_value_list(value) {
                wire.extend_from_slice(&parse_svcb_param_key(item)?.to_be_bytes());
            }
        }
        1 => {
            // alpn: comma-separated ALPN identifiers, each length-prefixed.
            for id in split_value_list(value) {
                let id = id.as_bytes();
                if id.is_empty() || id.len() > 255 {
                    anyhow::bail!("invalid ALPN identifier in HTTPS RR: {id:?}");
                }
                wire.push(id.len() as u8);
                wire.extend_from_slice(id);
            }
        }
        2 => anyhow::bail!("no-default-alpn must not carry a value"),
        3 => {
            let port: u16 = value
                .parse()
                .with_context(|| format!("invalid port in HTTPS RR: {value}"))?;
            wire.extend_from_slice(&port.to_be_bytes());
        }
        4 => {
            for address in split_value_list(value) {
                let address = address
                    .parse::<Ipv4Addr>()
                    .with_context(|| format!("invalid ipv4hint address {address}"))?;
                wire.extend_from_slice(&address.octets());
            }
        }
        5 => wire = decode_svcb_base64(value)?,
        6 => {
            for address in split_value_list(value) {
                let address = address
                    .parse::<Ipv6Addr>()
                    .with_context(|| format!("invalid ipv6hint address {address}"))?;
                wire.extend_from_slice(&address.octets());
            }
        }
        _ => wire = decode_svcb_base64(value)?,
    }

    Ok(wire)
}

/// Splits a comma-separated SvcParam list value, ignoring commas inside
/// double quotes, and strips surrounding whitespace/quotes from each item.
fn split_value_list(value: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut start = 0usize;
    let mut in_quotes = false;
    for (index, ch) in value.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                items.push(value[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    items.push(&value[start..]);

    items
        .into_iter()
        .map(|item| item.trim().trim_matches('"'))
        .filter(|item| !item.is_empty())
        .collect()
}

/// SVCB presentation values use unpadded base64 (RFC 9460 §2.2.6); tolerate
/// both the standard and URL-safe alphabets, with or without padding.
fn decode_svcb_base64(encoded: &str) -> Result<Vec<u8>> {
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    use base64::Engine as _;

    STANDARD_NO_PAD
        .decode(encoded)
        .or_else(|_| URL_SAFE_NO_PAD.decode(encoded))
        .or_else(|_| STANDARD.decode(encoded))
        .or_else(|_| URL_SAFE.decode(encoded))
        .context("invalid base64 value in HTTPS RR SvcParam")
}

fn parse_dns_json_hex_rdata(raw_rdata: &str) -> Result<Vec<u8>> {
    let raw_rdata = raw_rdata.trim();
    let encoded = raw_rdata
        .strip_prefix("\\#")
        .with_context(|| format!("unexpected HTTPS RR format: {raw_rdata}"))?
        .trim();
    let mut parts = encoded.split_whitespace();
    let expected_len: usize = parts
        .next()
        .context("missing HTTPS RR byte length")?
        .parse()
        .context("invalid HTTPS RR byte length")?;

    let mut bytes = Vec::with_capacity(expected_len);
    for part in parts {
        let byte = u8::from_str_radix(part, 16)
            .with_context(|| format!("invalid HTTPS RR hex byte {part}"))?;
        bytes.push(byte);
    }

    if bytes.len() != expected_len {
        anyhow::bail!(
            "HTTPS RR length mismatch, expected {expected_len} bytes, got {}",
            bytes.len()
        );
    }

    Ok(bytes)
}

fn parse_dns_name(data: &[u8]) -> Result<(String, usize)> {
    let mut labels = Vec::new();
    let mut offset = 0usize;

    loop {
        let Some(&label_len) = data.get(offset) else {
            anyhow::bail!("truncated DNS name in HTTPS RR");
        };
        offset += 1;

        if label_len == 0 {
            break;
        }

        if label_len & 0b1100_0000 != 0 {
            anyhow::bail!("compressed DNS names are unsupported in HTTPS RR parser");
        }

        let label_len = label_len as usize;
        if offset + label_len > data.len() {
            anyhow::bail!("truncated DNS label in HTTPS RR");
        }

        let label = std::str::from_utf8(&data[offset..offset + label_len])
            .context("invalid UTF-8 label in HTTPS RR")?;
        labels.push(label.to_string());
        offset += label_len;
    }

    Ok((labels.join("."), offset))
}

fn parse_ech_config_param(value: &[u8]) -> Result<Vec<u8>> {
    if value.len() < 2 {
        anyhow::bail!("ECH service parameter is too short");
    }

    let declared_len = u16::from_be_bytes([value[0], value[1]]) as usize;
    if value.len() != declared_len + 2 {
        anyhow::bail!(
            "ECH config length mismatch, declared {declared_len}, actual {}",
            value.len().saturating_sub(2)
        );
    }

    Ok(value.to_vec())
}

fn parse_ech_public_name(ech_config_list: &[u8]) -> Result<String> {
    let list_len = read_u16(ech_config_list, 0)? as usize;
    if ech_config_list.len() < 2 + list_len || list_len < 4 {
        anyhow::bail!("ECH config list is truncated");
    }

    let config = &ech_config_list[2..2 + list_len];
    let version = read_u16(config, 0)?;
    if version != 0xfe0d {
        anyhow::bail!("unsupported ECH version {version:#06x}");
    }

    let contents_len = read_u16(config, 2)? as usize;
    if config.len() < 4 + contents_len {
        anyhow::bail!("ECH config contents are truncated");
    }

    let mut offset = 4usize;
    offset += 1; // config_id
    offset += 2; // kem_id

    let public_key_len = read_u16(config, offset)? as usize;
    offset += 2 + public_key_len;

    let suites_len = read_u16(config, offset)? as usize;
    offset += 2 + suites_len;

    offset += 1; // maximum_name_length

    let public_name_len = *config
        .get(offset)
        .context("ECH public_name length is missing")? as usize;
    offset += 1;

    let public_name_bytes = config
        .get(offset..offset + public_name_len)
        .context("ECH public_name bytes are truncated")?;
    let public_name = std::str::from_utf8(public_name_bytes)
        .context("ECH public_name is not valid UTF-8")?
        .trim()
        .to_string();

    if public_name.is_empty() {
        anyhow::bail!("ECH public_name is empty");
    }

    Ok(public_name)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16> {
    let slice = bytes
        .get(offset..offset + 2)
        .context("truncated u16 field while parsing ECH config")?;
    Ok(u16::from_be_bytes([slice[0], slice[1]]))
}

fn extract_host(headers: &HeaderMap, uri: &http::Uri, config: &AppConfig) -> Option<String> {
    uri.authority()
        .map(|authority| authority.host().to_ascii_lowercase())
        .or_else(|| {
            headers
                .get(HOST)
                .and_then(|value| value.to_str().ok())
                .map(|value| {
                    value
                        .split(':')
                        .next()
                        .unwrap_or(value)
                        .to_ascii_lowercase()
                })
        })
        .or_else(|| config.proxy_domains.first().cloned())
}

fn should_skip_request_header(header_name: &str) -> bool {
    matches!(
        header_name.to_ascii_lowercase().as_str(),
        "connection"
            | "host"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "proxy-connection"
            | "te"
            | "trailers"
            | "transfer-encoding"
            | "upgrade"
    )
}

fn should_skip_response_header(header_name: &str) -> bool {
    matches!(
        header_name.to_ascii_lowercase().as_str(),
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailers"
            | "transfer-encoding"
            | "upgrade"
    )
}

fn simple_response(status: StatusCode, message: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .body(Full::new(Bytes::from(message.to_string())))
        .unwrap()
}

/// 判断上游响应是否像 Cloudflare 质询，并返回用于日志的摘要。
///
/// 参考 CFluxDo 的 CfChallengeClassifier：`cf-mitigated: challenge` 是 CF 的
/// 权威信号；没有该头时，只在 403/429/503 + HTML + 有 cf-ray 时视为可疑质询。
/// 上游 #26 是“上游 200/ECH 正常但浏览器卡在质询循环”，这类问题必须先拿到
/// cf-ray / cf-mitigated / content-type 才能定位，所以这里只记录，不改响应。
fn describe_cf_challenge(status: StatusCode, headers: &HeaderMap) -> Option<String> {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    if let Some(mitigated) = header("cf-mitigated") {
        if mitigated.to_ascii_lowercase().contains("challenge") {
            return Some(format!("cf-mitigated={mitigated}"));
        }
    }
    if matches!(status.as_u16(), 403 | 429 | 503) {
        let content_type = header("content-type").unwrap_or("");
        if content_type.to_ascii_lowercase().contains("text/html") && header("cf-ray").is_some() {
            return Some(format!(
                "status={status} content-type={content_type} cf-ray present"
            ));
        }
    }
    None
}

/// 端口绑定失败的上下文：在 Windows 上附带占用该端口的进程（上游 #10）。
fn bind_error_context(prefix: &str, address: &str, port: u16) -> String {
    match crate::platform::describe_tcp_port_owner(port) {
        Some(owner) => format!("{prefix} on {address}（{owner}）"),
        None => format!("{prefix} on {address}"),
    }
}

fn load_certificates(path: &std::path::Path) -> Result<Vec<CertificateDer<'static>>> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let mut reader = BufReader::new(file);
    rustls_pemfile::certs(&mut reader)
        .collect::<std::result::Result<Vec<_>, _>>()
        .context("failed to load certificate chain")
}

fn load_certificate_chain(bundle: &CertificateBundle) -> Result<Vec<CertificateDer<'static>>> {
    load_certificates(&bundle.server_cert_path)
}

fn load_private_key(path: &std::path::Path) -> Result<PrivateKeyDer<'static>> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let mut reader = BufReader::new(file);
    rustls_pemfile::private_key(&mut reader)
        .context("failed to parse private key")?
        .ok_or_else(|| anyhow::anyhow!("private key not found in {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::STANDARD_NO_PAD;
    use base64::Engine as _;

    /// Builds a minimal but structurally valid ECHConfigList so the parser
    /// (and the ECH public-name extraction) can be exercised end to end.
    fn sample_ech_config_list() -> Vec<u8> {
        let public_name = b"cloudflare-ech.com";
        let public_key = (1u8..=32).collect::<Vec<_>>();

        let mut contents = Vec::new();
        contents.push(1); // config_id
        contents.extend_from_slice(&0x0020u16.to_be_bytes()); // kem_id: X25519
        contents.extend_from_slice(&(public_key.len() as u16).to_be_bytes());
        contents.extend_from_slice(&public_key);
        contents.extend_from_slice(&4u16.to_be_bytes()); // cipher_suites length (2 x u16)
        contents.extend_from_slice(&0x0001u16.to_be_bytes()); // kdf: HKDF-SHA256
        contents.extend_from_slice(&0x0001u16.to_be_bytes()); // aead: AES-128-GCM
        contents.push(255); // maximum_name_length
        contents.push(public_name.len() as u8);
        contents.extend_from_slice(public_name);

        let mut config = Vec::new();
        config.extend_from_slice(&0xfe0du16.to_be_bytes()); // version
        config.extend_from_slice(&(contents.len() as u16).to_be_bytes());
        config.extend_from_slice(&contents);

        let mut list = Vec::new();
        list.extend_from_slice(&(config.len() as u16).to_be_bytes());
        list.extend_from_slice(&config);
        list
    }

    #[test]
    fn parses_rfc3597_hex_rdata() -> Result<()> {
        let ech = sample_ech_config_list();
        let mut wire = Vec::new();
        wire.extend_from_slice(&1u16.to_be_bytes()); // priority
        wire.push(0); // target name "."
        wire.extend_from_slice(&5u16.to_be_bytes()); // ech param key
        wire.extend_from_slice(&(ech.len() as u16).to_be_bytes());
        wire.extend_from_slice(&ech);

        let hex = format!(
            "\\# {} {}",
            wire.len(),
            wire.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
        );
        let binding = parse_https_answer(&hex)?;
        assert_eq!(binding.priority, 1);
        assert_eq!(binding.target_name, None);
        assert_eq!(binding.ech_config_list.as_deref(), Some(ech.as_slice()));
        assert_eq!(binding.ech_public_name.as_deref(), Some("cloudflare-ech.com"));
        Ok(())
    }

    #[test]
    fn parses_svc_params_presentation_format() -> Result<()> {
        let ech = sample_ech_config_list();
        let ech_b64 = STANDARD_NO_PAD.encode(&ech);
        let presentation =
            format!("1 . alpn=h3,h2 ipv4hint=104.16.132.229,104.16.133.229 ech={ech_b64}");
        let binding = parse_https_answer(&presentation)?;
        assert_eq!(binding.priority, 1);
        assert_eq!(binding.target_name, None);
        assert_eq!(binding.ech_config_list.as_deref(), Some(ech.as_slice()));
        assert_eq!(binding.ech_public_name.as_deref(), Some("cloudflare-ech.com"));
        Ok(())
    }

    #[test]
    fn parses_svc_params_with_target_name() -> Result<()> {
        let ech = sample_ech_config_list();
        let ech_b64 = STANDARD_NO_PAD.encode(&ech);
        let presentation = format!("1 edge.linux.do alpn=h2 ech={ech_b64}");
        let binding = parse_https_answer(&presentation)?;
        assert_eq!(binding.priority, 1);
        assert_eq!(binding.target_name.as_deref(), Some("edge.linux.do"));
        assert_eq!(binding.ech_config_list.as_deref(), Some(ech.as_slice()));
        assert_eq!(binding.ech_public_name.as_deref(), Some("cloudflare-ech.com"));
        Ok(())
    }

    #[test]
    fn rejects_unparseable_https_format() {
        assert!(parse_https_answer("this is not an HTTPS RR").is_err());
    }

    #[test]
    fn detects_cf_challenge_from_mitigated_header() {
        let mut headers = http::HeaderMap::new();
        headers.insert("cf-mitigated", http::HeaderValue::from_static("challenge"));
        assert!(describe_cf_challenge(http::StatusCode::OK, &headers).is_some());
    }

    #[test]
    fn detects_html_challenge_candidate_by_status_and_cf_ray() {
        let mut headers = http::HeaderMap::new();
        headers.insert(
            "content-type",
            http::HeaderValue::from_static("text/html; charset=utf-8"),
        );
        headers.insert("cf-ray", http::HeaderValue::from_static("abc123-FRA"));
        assert!(describe_cf_challenge(http::StatusCode::FORBIDDEN, &headers).is_some());
        // 200 的普通 HTML 不当作质询。
        assert!(describe_cf_challenge(http::StatusCode::OK, &headers).is_none());
    }

    #[test]
    fn ignores_non_html_403_and_plain_ok() {
        let mut headers = http::HeaderMap::new();
        headers.insert(
            "content-type",
            http::HeaderValue::from_static("application/json"),
        );
        headers.insert("cf-ray", http::HeaderValue::from_static("abc123-FRA"));
        assert!(describe_cf_challenge(http::StatusCode::FORBIDDEN, &headers).is_none());
        assert!(describe_cf_challenge(http::StatusCode::OK, &http::HeaderMap::new()).is_none());
    }

    #[test]
    fn log_path_drops_query_and_redacts_long_token_segments() {
        assert_eq!(
            redact_log_path("/t/topic/123?token=secret"),
            "/t/topic/123"
        );
        assert_eq!(
            redact_log_path("/activate/0123456789abcdef0123456789abcdef"),
            "/activate/[redacted]"
        );
        assert_eq!(
            redact_log_path("/reset/abc123def456ghi789"),
            "/reset/[redacted]"
        );
        assert_eq!(redact_log_path("/t/123"), "/t/123");
    }

    #[tokio::test]
    async fn race_tcp_connect_returns_the_reachable_address() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let reachable = listener.local_addr().unwrap();
        // 绑定后立刻释放，得到一个大概率拒绝连接的地址。
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap()
        };

        let (winner, _stream) = race_tcp_connect(reachable, closed).await.unwrap();
        assert_eq!(winner, reachable);
    }
}
