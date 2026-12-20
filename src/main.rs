use std::env;
use std::io;
use std::net::{TcpListener, ToSocketAddrs};

use location_service::handle_connection;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let address = env::var("HTTP_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_owned());
    let socket_address = address.to_socket_addrs()?.next().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "HTTP_ADDR resolved no address")
    })?;
    let listener = TcpListener::bind(socket_address)?;
    println!(
        "{{\"level\":\"info\",\"message\":\"location service listening\",\"addr\":\"{}\"}}",
        socket_address
    );

    for connection in listener.incoming() {
        match connection {
            Ok(stream) => {
                if let Err(error) = handle_connection(stream) {
                    eprintln!(
                        "{{\"level\":\"error\",\"message\":\"handle request\",\"error_kind\":\"{:?}\"}}",
                        error.kind()
                    );
                }
            }
            Err(error) => {
                eprintln!(
                    "{{\"level\":\"error\",\"message\":\"accept connection\",\"error_kind\":\"{:?}\"}}",
                    error.kind()
                );
            }
        }
    }

    Ok(())
}
