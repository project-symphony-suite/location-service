use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static REQUEST_SEQUENCE: AtomicU64 = AtomicU64::new(1);

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: &'static str,
    pub request_id: String,
}

pub fn response_for(method: &str, path: &str) -> Response {
    let request_id = next_request_id();
    let (status, content_type, body) = match (method, path) {
        ("GET", "/health") => (200, "application/json", r#"{"status":"ok"}"#),
        ("GET", "/ready") => (
            200,
            "application/json",
            r#"{"status":"ready","scope":"process-only"}"#,
        ),
        ("GET", "/metrics") => (
            200,
            "text/plain; version=0.0.4; charset=utf-8",
            "# HELP location_service_up Whether the location service is running.\n# TYPE location_service_up gauge\nlocation_service_up 1\n",
        ),
        ("GET", _) => (404, "application/json", r#"{"error":"not_found"}"#),
        _ => (405, "application/json", r#"{"error":"method_not_allowed"}"#),
    };

    Response {
        status,
        content_type,
        body,
        request_id,
    }
}

pub fn handle_connection(mut stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or("/");
    let mut header_line = String::new();
    while reader.read_line(&mut header_line)? > 0 {
        if header_line == "\r\n" || header_line == "\n" {
            break;
        }
        header_line.clear();
    }
    let response = response_for(method, path);
    let status_text = match response.status {
        200 => "OK",
        404 => "Not Found",
        _ => "Method Not Allowed",
    };

    write!(
        stream,
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nX-Request-ID: {}\r\nConnection: close\r\n\r\n{}",
        response.status,
        status_text,
        response.content_type,
        response.body.len(),
        response.request_id,
        response.body
    )?;
    stream.flush()?;
    println!(
        "{{\"level\":\"info\",\"message\":\"http_request\",\"status_code\":{},\"request_id\":\"{}\"}}",
        response.status, response.request_id
    );
    Ok(())
}

fn next_request_id() -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let sequence = REQUEST_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("{timestamp:x}-{sequence:x}")
}

#[cfg(test)]
mod tests {
    use super::response_for;

    #[test]
    fn health_is_process_healthy() {
        let response = response_for("GET", "/health");

        assert_eq!(response.status, 200);
        assert_eq!(response.body, r#"{"status":"ok"}"#);
        assert!(!response.request_id.is_empty());
    }

    #[test]
    fn readiness_is_explicitly_process_only() {
        let response = response_for("GET", "/ready");

        assert_eq!(response.status, 200);
        assert!(response.body.contains("process-only"));
    }

    #[test]
    fn metrics_have_a_service_up_gauge() {
        let response = response_for("GET", "/metrics");

        assert_eq!(response.status, 200);
        assert!(response.body.contains("location_service_up 1"));
    }

    #[test]
    fn unsupported_method_is_rejected() {
        assert_eq!(response_for("POST", "/health").status, 405);
    }
}
