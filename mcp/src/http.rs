//! STREAMABLE HTTP — only over TLS, only for signed-in sessions:
//!
//! * TLS from AO's TLS provider (`fndn_tls`: rustls on aws-lc-rs, the
//!   hybrid post-quantum key exchange first) with the certificate chain and
//!   key the listener is given (`--tls-cert`/`--tls-key`, else the settings
//!   `aoex.mcp.tls-cert`/`aoex.mcp.tls-key`); there is no plain-text mode;
//! * every request carries `Authorization: Bearer <session>` (`aoex usrm
//!   login`); the GATE asks ao-user who it is before the MCP layer sees the
//!   request (401 without a session that verifies, 403 refused, 503 when
//!   ao-user cannot be asked) and hands the caller on in the request's
//!   extensions ([`crate::server::Admitted`]); an answer is kept for
//!   [`ADMIT_TTL`] per session;
//! * an estate without accounts has no sessions: the listener does not start;
//! * the MCP endpoint is `/mcp` (stateless JSON answers); `Host` must be a
//!   loopback name, the listen address or an `--allowed-host`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use command_spec::rest::auth::{bearer, Caller, Denied};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use crate::server::{Admitted, AoMcp, Shared};

/// How long an admitted session is trusted before ao-user is asked again.
pub const ADMIT_TTL: Duration = Duration::from_secs(30);

/// The listener's TLS files.
#[derive(Debug, Clone)]
pub struct Tls {
    pub cert: PathBuf,
    pub key: PathBuf,
}

/// The rustls server configuration (AO's provider), HTTP/2 and HTTP/1.1.
pub fn server_config(tls: &Tls) -> Result<rustls::ServerConfig, String> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let at = |p: &Path, e: String| format!("{}: {e}", p.display());
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(&tls.cert)
        .map_err(|e| at(&tls.cert, e.to_string()))?
        .collect::<Result<_, _>>()
        .map_err(|e| at(&tls.cert, e.to_string()))?;
    if certs.is_empty() {
        return Err(at(&tls.cert, "no certificate in the file".into()));
    }
    let key = PrivateKeyDer::from_pem_file(&tls.key).map_err(|e| at(&tls.key, e.to_string()))?;
    let mut cfg = fndn_tls::server_builder().with_no_client_auth().with_single_cert(certs, key).map_err(|e| at(&tls.cert, e.to_string()))?;
    cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(cfg)
}

/// The sessions admitted lately.
#[derive(Default)]
pub struct Admissions {
    map: Mutex<HashMap<String, (Caller, Instant)>>,
}

impl Admissions {
    fn get(&self, token: &str) -> Option<Caller> {
        let m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        m.get(token).filter(|(_, at)| at.elapsed() < ADMIT_TTL).map(|(c, _)| c.clone())
    }
    fn put(&self, token: &str, c: &Caller) {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|_, (_, at)| at.elapsed() < ADMIT_TTL);
        m.insert(token.to_string(), (c.clone(), Instant::now()));
    }
}

#[derive(Clone)]
struct GateState {
    shared: Arc<Shared>,
    admitted: Arc<Admissions>,
}

fn denied(d: &Denied) -> Response {
    let status = StatusCode::from_u16(d.status()).unwrap_or(StatusCode::FORBIDDEN);
    let body = serde_json::json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32001, "message": d.reason()}}).to_string();
    let mut r = (status, [(header::CONTENT_TYPE, "application/json")], body).into_response();
    if status == StatusCode::UNAUTHORIZED {
        r.headers_mut().insert(header::WWW_AUTHENTICATE, header::HeaderValue::from_static("Bearer realm=\"ao\""));
    }
    r
}

/// THE GATE: no request reaches the MCP layer without an admitted session.
async fn gate(State(s): State<GateState>, mut req: Request, next: Next) -> Response {
    let token = bearer(req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()));
    let caller = match token.as_deref().and_then(|t| s.admitted.get(t)) {
        Some(c) => c,
        None => {
            let (authz, t) = (s.shared.authz.clone(), token.clone());
            // ao-user is a process: asked off the runtime's threads
            let r = tokio::task::spawn_blocking(move || crate::access::http_caller(authz.as_ref(), t.as_deref()))
                .await
                .unwrap_or_else(|e| Err(Denied::Unavailable(e.to_string())));
            match r {
                Ok(c) => {
                    if let Some(t) = &token {
                        s.admitted.put(t, &c);
                    }
                    c
                }
                Err(d) => return denied(&d),
            }
        }
    };
    req.extensions_mut().insert(Admitted { caller, token: token.unwrap_or_default() });
    next.run(req).await
}

/// The hosts a request may name: the loopback names, the listen address's
/// host, and the ones given.
pub fn allowed_hosts(addr: &SocketAddr, extra: &[String]) -> Vec<String> {
    let mut h: Vec<String> = vec!["localhost".into(), "127.0.0.1".into(), "::1".into()];
    if !addr.ip().is_unspecified() {
        h.push(addr.ip().to_string());
    }
    h.extend(extra.iter().cloned());
    h.sort();
    h.dedup();
    h
}

/// SERVE until SIGINT / SIGTERM.
pub async fn serve(shared: Arc<Shared>, addr: SocketAddr, tls: Tls, extra_hosts: Vec<String>) -> Result<(), String> {
    if !command_spec::rest::auth::enrolled() {
        return Err("no accounts are enrolled on this estate: the HTTP listener serves signed-in sessions only (use --transport stdio, or enrol accounts with aoex usrm)".into());
    }
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_config(&tls)?));
    let mut config = StreamableHttpServerConfig::default();
    config.legacy_session_mode = false;
    config.json_response = true;
    config.allowed_hosts = allowed_hosts(&addr, &extra_hosts);
    let factory = shared.clone();
    let mcp: StreamableHttpService<AoMcp, LocalSessionManager> = StreamableHttpService::new(move || Ok(AoMcp::http(factory.clone())), Default::default(), config);
    let state = GateState { shared, admitted: Arc::new(Admissions::default()) };
    let app = axum::Router::new().route_service("/mcp", mcp).layer(axum::middleware::from_fn_with_state(state, gate));
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| format!("bind {addr}: {e}"))?;
    let bound = listener.local_addr().map_err(|e| e.to_string())?;
    eprintln!("aoex mcp: serving https://{bound}/mcp (TLS: {}; signed-in sessions only)", fndn_tls::PROVIDER_NAME);
    let stop = shutdown();
    tokio::pin!(stop);
    loop {
        let sock = tokio::select! {
            _ = &mut stop => break,
            r = listener.accept() => match r {
                Ok((s, _)) => s,
                Err(_) => { tokio::time::sleep(Duration::from_millis(50)).await; continue }
            },
        };
        let (acceptor, app) = (acceptor.clone(), app.clone());
        tokio::spawn(async move {
            let Ok(Ok(tls)) = tokio::time::timeout(Duration::from_secs(10), acceptor.accept(sock)).await else { return };
            let svc = hyper_util::service::TowerToHyperService::new(app);
            let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new()).serve_connection(TokioIo::new(tls), svc).await;
        });
    }
    eprintln!("aoex mcp: stopped");
    Ok(())
}

/// SIGINT or SIGTERM.
pub async fn shutdown() {
    #[cfg(unix)]
    {
        let mut term = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(t) => t,
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hosts_a_request_may_name() {
        let a: SocketAddr = "0.0.0.0:7999".parse().unwrap();
        assert_eq!(allowed_hosts(&a, &["ao01.example".into()]), ["127.0.0.1", "::1", "ao01.example", "localhost"]);
        let a: SocketAddr = "10.0.0.5:7999".parse().unwrap();
        assert!(allowed_hosts(&a, &[]).contains(&"10.0.0.5".to_string()));
    }

    #[test]
    fn missing_tls_files_are_named() {
        let e = server_config(&Tls { cert: "/nonexistent/c.pem".into(), key: "/nonexistent/k.pem".into() }).unwrap_err();
        assert!(e.contains("/nonexistent/c.pem"), "{e}");
    }

    #[test]
    fn an_admission_is_kept_for_a_while() {
        let a = Admissions::default();
        let c = Caller { user: "ann".into(), via: "session".into() };
        assert!(a.get("t").is_none());
        a.put("t", &c);
        assert_eq!(a.get("t"), Some(c));
        assert!(a.get("u").is_none());
    }
}
