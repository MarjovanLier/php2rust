//! The server of a converted site app: hyper on one thread, which answers one connection at
//! a time and one request on each, as `php -S` does (P2R-712, P2R-723).

use std::convert::Infallible;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Instant;

use app::php2rust::{database, web};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{HeaderName, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;

/// PHP's `post_max_size` of `8M`, in bytes.
const POST_MAX_SIZE: usize = 8 * 1024 * 1024;

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let (Some(address), None) = (arguments.next(), arguments.next()) else {
        return stop("usage: DB_DATABASE=<sqlite file> APP_KEY=<key> app <address>");
    };
    let Ok(path) = std::env::var("DB_DATABASE") else {
        return stop("DB_DATABASE names no SQLite file");
    };
    // Laravel would read `.env`, which the converted server does not (P2R-702, P2R-712).
    if std::path::Path::new(".env").exists() {
        return stop(".env exists, which Laravel would read and the converted app does not");
    }
    if let Err(error) = database::open(&path) {
        return stop(&format!("{path}: {error}"));
    }
    if let Err(line) = web::start() {
        return stop(&line);
    }
    match tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()
    {
        Ok(runtime) => runtime.block_on(serve(&address)),
        Err(error) => stop(&error.to_string()),
    }
}

/// Listens on `address` and answers each connection in turn; it ends only when it cannot
/// listen, or when the app is down for maintenance (P2R-60).
async fn serve(address: &str) -> ExitCode {
    let listener = match TcpListener::bind(address).await {
        Ok(listener) => listener,
        Err(error) => return stop(&format!("{address}: {error}")),
    };
    loop {
        let Ok((stream, peer)) = listener.accept().await else {
            continue;
        };
        if std::path::Path::new("storage/framework/maintenance.php").exists() {
            return stop(
                "storage/framework/maintenance.php exists, and maintenance mode is not converted (P2R-60)",
            );
        }
        let connection = http1::Builder::new().keep_alive(false).serve_connection(
            TokioIo::new(stream),
            service_fn(move |request| answer(request, peer)),
        );
        // A connection that the client breaks ends alone, and the server goes on.
        let _ = connection.await;
    }
}

/// The answer of `php2rust::web` to `request` from `peer`, written as hyper sends it.
async fn answer(
    request: Request<Incoming>,
    peer: SocketAddr,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let arrived = Instant::now();
    let (parts, body) = request.into_parts();
    // A body over the limit, or one the client breaks off, is not read.
    let read = Limited::new(body, POST_MAX_SIZE).collect().await;
    let body = read.ok().map(|collected| collected.to_bytes());
    let headers: Vec<(String, Vec<u8>)> = parts
        .headers
        .iter()
        .map(|(name, value)| (name.as_str().to_owned(), value.as_bytes().to_vec()))
        .collect();
    let answer = web::handle(
        parts.method.as_str(),
        &parts.uri.to_string(),
        &headers,
        body.as_deref(),
        &peer.ip().to_string(),
        arrived,
    );
    let mut response = Response::new(Full::new(Bytes::from(answer.body)));
    *response.status_mut() =
        StatusCode::from_u16(answer.status).expect("the app answers with a status of 100 to 999");
    for (name, value) in answer.headers {
        response.headers_mut().append(
            HeaderName::from_bytes(name.as_bytes()).expect("a header name of the app"),
            HeaderValue::from_bytes(&value).expect("a header value the app wrote"),
        );
    }
    Ok(response)
}

/// Ends the server with one line on stderr.
fn stop(line: &str) -> ExitCode {
    eprintln!("app: {line}");
    ExitCode::FAILURE
}
