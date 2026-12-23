use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

use location_service::{handle_connection, response_for};

#[test]
fn health_endpoint_returns_status_and_request_id() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral address");
    let address = listener.local_addr().expect("read local address");
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept test connection");
        handle_connection(stream).expect("handle test connection");
    });

    let mut client = TcpStream::connect(address).expect("connect to test server");
    client
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .expect("send HTTP request");
    let mut response = String::new();
    client
        .read_to_string(&mut response)
        .expect("read HTTP response");
    server.join().expect("join test server");

    assert!(response.starts_with("HTTP/1.1 200 OK"));
    assert!(response.contains("X-Request-ID:"));
    assert!(response.ends_with(r#"{"status":"ok"}"#));
}

#[test]
fn location_update_can_be_found_nearby() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral address");
    let address = listener.local_addr().expect("read local address");
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        handle_connection(stream).expect("handle request");
    });
    let mut client = TcpStream::connect(address).expect("connect");
    let body = r#"{"driverId":"driver-test","lat":37.7,"lng":-122.4,"updatedAt":0}"#;
    write!(
        client,
        "POST /v1/location/update HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    )
    .expect("send update");
    let mut response = String::new();
    client.read_to_string(&mut response).expect("read response");
    server.join().expect("join server");
    assert!(response.starts_with("HTTP/1.1 200 OK"));
    assert!(response.contains("updated"));

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind nearby address");
    let address = listener.local_addr().expect("read address");
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        handle_connection(stream).expect("handle nearby");
    });
    let mut client = TcpStream::connect(address).expect("connect nearby");
    client.write_all(b"GET /v1/location/nearby?lat=37.7&lng=-122.4&radiusKm=1 HTTP/1.1\r\nHost: localhost\r\n\r\n").expect("send query");
    let mut response = String::new();
    client.read_to_string(&mut response).expect("read nearby");
    server.join().expect("join nearby");
    assert!(response.starts_with("HTTP/1.1 200 OK"));
    assert!(response.contains("driver-test"));
}

#[test]
fn ready_checks_the_configured_redis_store() {
    let response = response_for("GET", "/ready");
    assert_eq!(response.status, 200);
    assert!(response.body.contains("ready"));
}

#[test]
fn expired_driver_presence_is_removed_from_geo_results() {
    let driver_id = format!("driver-ttl-{}", std::process::id());
    let body = format!(r#"{{"driverId":"{driver_id}","lat":37.7,"lng":-122.4,"updatedAt":0}}"#);
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind update address");
    let address = listener.local_addr().expect("read update address");
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept update");
        handle_connection(stream).expect("handle update");
    });
    let mut client = TcpStream::connect(address).expect("connect update");
    write!(
        client,
        "POST /v1/location/update HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    )
    .expect("send update");
    let mut update_response = String::new();
    client
        .read_to_string(&mut update_response)
        .expect("read update response");
    server.join().expect("join update server");
    assert!(update_response.starts_with("HTTP/1.1 200 OK"));

    thread::sleep(std::time::Duration::from_millis(2100));
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind nearby address");
    let address = listener.local_addr().expect("read nearby address");
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept nearby request");
        handle_connection(stream).expect("handle nearby request");
    });
    let mut client = TcpStream::connect(address).expect("connect nearby request");
    client
        .write_all(b"GET /v1/location/nearby?lat=37.7&lng=-122.4&radiusKm=1 HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .expect("send nearby request");
    let mut nearby_response = String::new();
    client
        .read_to_string(&mut nearby_response)
        .expect("read nearby response");
    server.join().expect("join nearby server");
    assert!(nearby_response.starts_with("HTTP/1.1 200 OK"));
    assert!(!nearby_response.contains(&driver_id));
}

#[test]
fn reject_duplicate_and_truncated_headers() -> std::io::Result<()> {
    for request in [
        "GET /health HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\n".to_owned(),
        "GET /health HTTP/1.1\r\n".to_owned(),
        format!(
            "GET /health HTTP/1.1\r\nHost: {}\r\n\r\n",
            "a".repeat(16384)
        ),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let mut client = TcpStream::connect(listener.local_addr()?)?;
        let (stream, _) = listener.accept()?;
        client.write_all(request.as_bytes())?;
        client.shutdown(std::net::Shutdown::Write)?;
        assert_eq!(
            handle_connection(stream)
                .expect_err("invalid headers")
                .kind(),
            std::io::ErrorKind::InvalidData
        );
    }
    Ok(())
}
