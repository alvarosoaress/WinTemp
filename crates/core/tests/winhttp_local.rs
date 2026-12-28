#![cfg(windows)]

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use monitor_core::net::{HttpClient, HttpError, WinHttpClient};

struct TestServer {
    addr: SocketAddr,
    handle: thread::JoinHandle<()>,
    requests: Option<mpsc::Receiver<String>>,
}

fn read_request_headers(stream: &mut TcpStream) -> String {
    let mut data = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => {
                data.extend_from_slice(&buf[..read]);
                if data.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

fn spawn_server(response: Vec<u8>, delay_before_response: Duration, capture: bool) -> TestServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local");
    let addr = listener.local_addr().expect("endereço local");
    let (sender, receiver) = mpsc::channel();
    let handle = thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let request = read_request_headers(&mut stream);
        if capture {
            let _ = sender.send(request);
        }
        if !delay_before_response.is_zero() {
            thread::sleep(delay_before_response);
        }
        let _ = stream.write_all(&response);
        let _ = stream.flush();
        let _ = stream.shutdown(Shutdown::Both);
    });
    TestServer {
        addr,
        handle,
        requests: capture.then_some(receiver),
    }
}

fn http_response(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut head = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

#[test]
fn winhttp_local_gets_json() {
    let body = br#"{"ok":true,"temp":29.3}"#;
    let server = spawn_server(
        http_response(
            "200 OK",
            &[("Content-Type", "application/json"), ("X-Teste", "ok")],
            body,
        ),
        Duration::ZERO,
        true,
    );
    let client = WinHttpClient::new(Duration::from_secs(3), Duration::from_secs(8));
    let url = format!("http://{}/v1/test?x=1&name=S%C3%A3o", server.addr);
    let response = client
        .get(&url, &[("X-Custom", "abc")])
        .expect("resposta 200");
    assert_eq!(response.status, 200);
    assert_eq!(response.body, body);
    let content_type = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.as_str());
    assert_eq!(content_type, Some("application/json"));
    assert!(
        response
            .headers
            .iter()
            .any(|(name, value)| name.eq_ignore_ascii_case("x-teste") && value == "ok"),
        "{:?}",
        response.headers
    );

    let request = server
        .requests
        .as_ref()
        .expect("captura habilitada")
        .recv_timeout(Duration::from_secs(2))
        .expect("requisição capturada");
    server.handle.join().unwrap();
    let lower = request.to_ascii_lowercase();
    assert!(
        request.starts_with("GET /v1/test?x=1&name=S%C3%A3o HTTP/1.1\r\n"),
        "{request}"
    );
    assert!(
        lower.contains("user-agent: monitordebarra/0.1 (windows)"),
        "{request}"
    );
    assert!(lower.contains("accept: application/json"), "{request}");
    assert!(lower.contains("x-custom: abc"), "{request}");
}

#[test]
fn winhttp_local_reads_retry_after_on_429() {
    let body = br#"{"error":true,"reason":"rate limited"}"#;
    let server = spawn_server(
        http_response(
            "429 Too Many Requests",
            &[("Content-Type", "application/json"), ("Retry-After", "7")],
            body,
        ),
        Duration::ZERO,
        false,
    );
    let client = WinHttpClient::new(Duration::from_secs(3), Duration::from_secs(8));
    let url = format!("http://{}/v1/forecast", server.addr);
    let response = client
        .get(&url, &[])
        .expect("429 é resposta, não erro de transporte");
    assert_eq!(response.status, 429);
    assert_eq!(response.body, body);
    let retry_after = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
        .map(|(_, value)| value.as_str());
    assert_eq!(retry_after, Some("7"), "{:?}", response.headers);
    assert_eq!(
        monitor_core::weather::parse_retry_after(&response.headers, 0),
        Some(7)
    );
    server.handle.join().unwrap();
}

#[test]
fn winhttp_local_does_not_follow_redirects_to_another_host() {
    // Servidor de destino: não pode receber nenhuma conexão.
    let target = TcpListener::bind("127.0.0.1:0").expect("bind destino");
    let target_addr = target.local_addr().expect("endereço destino");
    target.set_nonblocking(true).unwrap();

    let location = format!("http://{target_addr}/roubado?lat=-23.55&lon=-46.63");
    let server = spawn_server(
        http_response("302 Found", &[("Location", location.as_str())], b""),
        Duration::ZERO,
        false,
    );
    let client = WinHttpClient::new(Duration::from_secs(3), Duration::from_secs(8));
    let url = format!(
        "http://{}/v1/forecast?latitude=-23.5500&longitude=-46.6300",
        server.addr
    );
    let response = client
        .get(&url, &[])
        .expect("302 deve voltar como resposta, sem seguir o redirecionamento");
    assert_eq!(response.status, 302, "{:?}", response.headers);
    assert_eq!(response.body, b"");
    server.handle.join().unwrap();

    // O destino do Location nunca foi conectado.
    let mut buf = [0u8; 512];
    match target.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        Ok((mut stream, _)) => {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let _ = stream.read(&mut buf);
            panic!("redirecionamento foi seguido até o outro host");
        }
        Err(error) => panic!("erro inesperado no listener destino: {error}"),
    }
}

#[test]
fn winhttp_local_times_out_after_total_timeout() {
    let server = spawn_server(
        http_response("200 OK", &[], b"{}"),
        Duration::from_millis(2500),
        false,
    );
    let client = WinHttpClient::new(Duration::from_secs(1), Duration::from_secs(1));
    let url = format!("http://{}/devagar", server.addr);
    let started = Instant::now();
    let error = client
        .get(&url, &[])
        .expect_err("deveria estourar o tempo total");
    let elapsed = started.elapsed();
    assert!(matches!(error, HttpError::Timeout), "{error:?}");
    assert!(
        elapsed >= Duration::from_millis(500),
        "voltou cedo demais: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(2300),
        "demorou demais: {elapsed:?}"
    );
    server.handle.join().unwrap();
}

#[test]
fn winhttp_local_rejects_oversized_body() {
    let mut response =
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n".to_vec();
    response.extend(std::iter::repeat_n(b'a', 512 * 1024 + 1024));
    let server = spawn_server(response, Duration::ZERO, false);
    let client = WinHttpClient::new(Duration::from_secs(3), Duration::from_secs(8));
    let url = format!("http://{}/grande", server.addr);
    let error = client
        .get(&url, &[])
        .expect_err("corpo acima de 512 KiB deveria falhar");
    assert!(matches!(error, HttpError::TooLarge), "{error:?}");
    server.handle.join().unwrap();
}

#[test]
fn winhttp_local_maps_connection_refused_to_network() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let client = WinHttpClient::new(Duration::from_secs(3), Duration::from_secs(5));
    let error = client
        .get(&format!("http://{addr}/"), &[])
        .expect_err("porta fechada deveria falhar");
    match &error {
        HttpError::Network(message) => {
            assert!(!message.contains("http://"), "{message}");
            assert!(!message.contains("127.0.0.1"), "{message}");
        }
        other => panic!("erro inesperado: {other:?}"),
    }
}

#[test]
fn winhttp_local_rejects_unsupported_scheme() {
    let client = WinHttpClient::new(Duration::from_secs(1), Duration::from_secs(1));
    let error = client
        .get("ftp://example.com/arquivo", &[])
        .expect_err("esquema não suportado");
    assert!(matches!(error, HttpError::Protocol(_)), "{error:?}");

    let error = client
        .get("https://example.com/\r\nX-Injected: 1", &[])
        .expect_err("URL com CRLF");
    assert!(matches!(error, HttpError::Protocol(_)), "{error:?}");

    let error = client
        .get("http://example.com/", &[("X-Teste", "a\r\nInjected: 1")])
        .expect_err("cabeçalho com CRLF");
    assert!(matches!(error, HttpError::Protocol(_)), "{error:?}");
}
