use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

use location_service::handle_connection;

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
