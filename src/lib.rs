use redis::{Client as RedisClient, Commands};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::env;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::{
    OnceLock, RwLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::{SystemTime, UNIX_EPOCH};

static REQUEST_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static LOCATIONS: OnceLock<Result<Box<dyn LocationStore + Send + Sync>, StoreError>> =
    OnceLock::new();
const MAX_BODY: usize = 8192;
const GEO_KEY: &str = "ps:location:drivers:geo";
const LAST_SEEN_KEY: &str = "ps:location:drivers:last-seen";

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Location {
    pub driver_id: String,
    pub lat: f64,
    pub lng: f64,
    pub updated_at: u128,
}

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
    pub request_id: String,
}

trait LocationStore: Send + Sync {
    fn upsert(&self, location: Location) -> Result<(), StoreError>;
    fn nearby(
        &self,
        lat: f64,
        lng: f64,
        radius_km: f64,
    ) -> Result<Vec<(f64, Location)>, StoreError>;
    fn ready(&self) -> Result<(), StoreError>;
}

#[derive(Clone, Copy, Debug)]
enum StoreError {
    LockPoisoned,
    Unavailable,
}

struct InMemoryLocationStore {
    items: RwLock<HashMap<String, Location>>,
}
impl LocationStore for InMemoryLocationStore {
    fn upsert(&self, location: Location) -> Result<(), StoreError> {
        self.items
            .write()
            .map_err(|_| StoreError::LockPoisoned)?
            .insert(location.driver_id.clone(), location);
        Ok(())
    }
    fn nearby(
        &self,
        lat: f64,
        lng: f64,
        radius_km: f64,
    ) -> Result<Vec<(f64, Location)>, StoreError> {
        let mut items = self
            .items
            .read()
            .map_err(|_| StoreError::LockPoisoned)?
            .values()
            .filter_map(|item| {
                let distance = distance_km(lat, lng, item.lat, item.lng);
                (distance <= radius_km).then(|| (distance, item.clone()))
            })
            .collect::<Vec<_>>();
        items.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(items)
    }

    fn ready(&self) -> Result<(), StoreError> {
        Ok(())
    }
}

struct RedisLocationStore {
    client: RedisClient,
    ttl_seconds: u64,
}

impl RedisLocationStore {
    fn new(url: &str, ttl_seconds: u64) -> Result<Self, StoreError> {
        let client = RedisClient::open(url).map_err(|_| StoreError::Unavailable)?;
        Ok(Self {
            client,
            ttl_seconds,
        })
    }

    fn connection(&self) -> Result<redis::Connection, StoreError> {
        let timeout = std::time::Duration::from_secs(2);
        let connection = self
            .client
            .get_connection_with_timeout(timeout)
            .map_err(|_| StoreError::Unavailable)?;
        connection
            .set_read_timeout(Some(timeout))
            .map_err(|_| StoreError::Unavailable)?;
        connection
            .set_write_timeout(Some(timeout))
            .map_err(|_| StoreError::Unavailable)?;
        Ok(connection)
    }

    fn presence_key(driver_id: &str) -> String {
        format!("ps:location:drivers:presence:{driver_id}")
    }

    fn remove_members(
        connection: &mut redis::Connection,
        driver_ids: &[String],
    ) -> Result<(), StoreError> {
        if driver_ids.is_empty() {
            return Ok(());
        }
        redis::pipe()
            .atomic()
            .cmd("ZREM")
            .arg(LAST_SEEN_KEY)
            .arg(driver_ids)
            .cmd("ZREM")
            .arg(GEO_KEY)
            .arg(driver_ids)
            .query::<()>(connection)
            .map_err(|_| StoreError::Unavailable)
    }
}

impl LocationStore for RedisLocationStore {
    fn upsert(&self, location: Location) -> Result<(), StoreError> {
        let payload = serde_json::to_string(&location).map_err(|_| StoreError::Unavailable)?;
        let mut connection = self.connection()?;
        redis::pipe()
            .atomic()
            .cmd("GEOADD")
            .arg(GEO_KEY)
            .arg(location.lng)
            .arg(location.lat)
            .arg(&location.driver_id)
            .cmd("SET")
            .arg(Self::presence_key(&location.driver_id))
            .arg(payload)
            .arg("EX")
            .arg(self.ttl_seconds)
            .cmd("ZADD")
            .arg(LAST_SEEN_KEY)
            .arg(location.updated_at as f64)
            .arg(&location.driver_id)
            .query::<()>(&mut connection)
            .map_err(|_| StoreError::Unavailable)
    }

    fn nearby(
        &self,
        lat: f64,
        lng: f64,
        radius_km: f64,
    ) -> Result<Vec<(f64, Location)>, StoreError> {
        let mut connection = self.connection()?;
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_millis());
        let cutoff_ms = now_ms.saturating_sub(u128::from(self.ttl_seconds) * 1000);
        let expired: Vec<String> = redis::cmd("ZRANGEBYSCORE")
            .arg(LAST_SEEN_KEY)
            .arg("-inf")
            .arg(cutoff_ms as f64)
            .query(&mut connection)
            .map_err(|_| StoreError::Unavailable)?;
        Self::remove_members(&mut connection, &expired)?;

        let matches: Vec<(String, f64)> = redis::cmd("GEOSEARCH")
            .arg(GEO_KEY)
            .arg("FROMLONLAT")
            .arg(lng)
            .arg(lat)
            .arg("BYRADIUS")
            .arg(radius_km)
            .arg("km")
            .arg("WITHDIST")
            .arg("ASC")
            .query(&mut connection)
            .map_err(|_| StoreError::Unavailable)?;

        let mut locations = Vec::with_capacity(matches.len());
        let mut missing = Vec::new();
        for (driver_id, distance) in matches {
            let payload: Option<String> = connection
                .get(Self::presence_key(&driver_id))
                .map_err(|_| StoreError::Unavailable)?;
            if let Some(payload) = payload {
                let location =
                    serde_json::from_str(&payload).map_err(|_| StoreError::Unavailable)?;
                locations.push((distance, location));
            } else {
                missing.push(driver_id);
            }
        }
        Self::remove_members(&mut connection, &missing)?;
        Ok(locations)
    }

    fn ready(&self) -> Result<(), StoreError> {
        let mut connection = self.connection()?;
        let result: String = redis::cmd("PING")
            .query(&mut connection)
            .map_err(|_| StoreError::Unavailable)?;
        (result == "PONG")
            .then_some(())
            .ok_or(StoreError::Unavailable)
    }
}

fn location_store() -> Result<&'static (dyn LocationStore + Send + Sync), StoreError> {
    let store = LOCATIONS.get_or_init(|| {
        if let Ok(url) = env::var("REDIS_URL") {
            let ttl_seconds = match env::var("LOCATION_TTL_SECONDS") {
                Ok(value) => value.parse::<u64>().map_err(|_| StoreError::Unavailable)?,
                Err(env::VarError::NotPresent) => 120,
                Err(_) => return Err(StoreError::Unavailable),
            };
            if !(1..=86_400).contains(&ttl_seconds) {
                return Err(StoreError::Unavailable);
            }
            return RedisLocationStore::new(&url, ttl_seconds)
                .map(|store| Box::new(store) as Box<dyn LocationStore + Send + Sync>);
        }
        Ok(Box::new(InMemoryLocationStore {
            items: RwLock::new(HashMap::new()),
        }) as Box<dyn LocationStore + Send + Sync>)
    });
    store.as_deref().map_err(|error| *error)
}

pub fn response_for(method: &str, path: &str) -> Response {
    let request_id = next_request_id();
    let (status, content_type, body) = match (method, path) {
        ("GET", "/health") => (200, "application/json", r#"{"status":"ok"}"#.to_owned()),
        ("GET", "/ready") => match location_store().and_then(LocationStore::ready) {
            Ok(()) => (200, "application/json", r#"{"status":"ready"}"#.to_owned()),
            Err(_) => (503, "application/json", r#"{"status":"unavailable"}"#.to_owned()),
        },
        ("GET", "/metrics") => (200, "text/plain; version=0.0.4; charset=utf-8", "# HELP location_service_up Whether the service is running.\n# TYPE location_service_up gauge\nlocation_service_up 1\n".to_owned()),
        ("GET", _) => (404, "application/json", r#"{"error":"not_found"}"#.to_owned()),
        _ => (405, "application/json", r#"{"error":"method_not_allowed"}"#.to_owned()),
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
    stream.set_write_timeout(Some(std::time::Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut headers = reader.by_ref().take(16 * 1024);
    let mut request_line = String::new();
    if headers.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/");
    let mut length = None;
    let mut header_line = String::new();
    loop {
        if headers.read_line(&mut header_line)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "incomplete or oversized headers",
            ));
        }
        if header_line == "\r\n" || header_line == "\n" {
            break;
        }
        if let Some((name, value)) = header_line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            if length.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "duplicate Content-Length",
                ));
            }
            length = Some(value.trim().parse::<usize>().unwrap_or(usize::MAX));
        }
        header_line.clear();
    }
    let content_length = length.unwrap_or(0);
    let response = if method == "POST" && path == "/v1/location/update" {
        if content_length == 0 || content_length > MAX_BODY {
            json_response(413, r#"{"error":"invalid_body_size"}"#.to_owned())
        } else {
            let mut body = vec![0; content_length];
            if reader.read_exact(&mut body).is_err() {
                json_response(400, r#"{"error":"invalid_body"}"#.to_owned())
            } else {
                handle_update(&body)
            }
        }
    } else if method == "GET" && path == "/v1/location/nearby" {
        handle_nearby(target)
    } else {
        response_for(method, path)
    };
    let status_text = match response.status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        _ => "Error",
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

fn handle_update(body: &[u8]) -> Response {
    let mut location: Location = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(_) => return json_response(400, r#"{"error":"invalid_location"}"#.to_owned()),
    };
    if location.driver_id.trim().is_empty()
        || location.driver_id.len() > 100
        || !location.lat.is_finite()
        || !(-90.0..=90.0).contains(&location.lat)
        || !location.lng.is_finite()
        || !(-180.0..=180.0).contains(&location.lng)
    {
        return json_response(400, r#"{"error":"invalid_location"}"#.to_owned());
    }
    location.updated_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    let payload = match serde_json::to_string(&location) {
        Ok(payload) => payload,
        Err(_) => return json_response(500, r#"{"error":"serialization_failed"}"#.to_owned()),
    };
    if location_store()
        .and_then(|store| store.upsert(location))
        .is_err()
    {
        return json_response(503, r#"{"error":"location_store_unavailable"}"#.to_owned());
    }
    json_response(
        200,
        format!("{{\"status\":\"updated\",\"location\":{payload}}}"),
    )
}

fn handle_nearby(target: &str) -> Response {
    let query = target.split_once('?').map_or("", |(_, query)| query);
    let mut lat = None;
    let mut lng = None;
    let mut radius = None;
    for part in query.split('&') {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let field = match key {
            "lat" => &mut lat,
            "lng" => &mut lng,
            "radiusKm" => &mut radius,
            _ => continue,
        };
        let Ok(number) = value.parse::<f64>() else {
            return json_response(
                400,
                r#"{"error":"invalid_coordinates_or_radius"}"#.to_owned(),
            );
        };
        if field.replace(number).is_some() {
            return json_response(400, r#"{"error":"duplicate_parameter"}"#.to_owned());
        }
    }
    let radius = radius.unwrap_or(5.0);
    let (Some(lat), Some(lng)) = (lat, lng) else {
        return json_response(400, r#"{"error":"lat_and_lng_required"}"#.to_owned());
    };
    if !lat.is_finite()
        || !lng.is_finite()
        || !(-90.0..=90.0).contains(&lat)
        || !(-180.0..=180.0).contains(&lng)
        || !(0.0..=100.0).contains(&radius)
    {
        return json_response(
            400,
            r#"{"error":"invalid_coordinates_or_radius"}"#.to_owned(),
        );
    }
    let items = match location_store().and_then(|store| store.nearby(lat, lng, radius)) {
        Ok(items) => items,
        Err(_) => {
            return json_response(503, r#"{"error":"location_store_unavailable"}"#.to_owned());
        }
    };
    let results: Vec<serde_json::Value> = items
        .into_iter()
        .map(|(distance, location)| {
            let mut value = match serde_json::to_value(location) {
                Ok(value) => value,
                Err(_) => return serde_json::Value::Null,
            };
            if let Some(object) = value.as_object_mut() {
                object.insert("distanceKm".to_owned(), serde_json::json!(distance));
            }
            value
        })
        .collect();
    json_response(
        200,
        serde_json::json!({"items":results,"total":results.len()}).to_string(),
    )
}

fn json_response(status: u16, body: String) -> Response {
    Response {
        status,
        content_type: "application/json",
        body,
        request_id: next_request_id(),
    }
}
fn distance_km(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> f64 {
    let rad = std::f64::consts::PI / 180.0;
    let dlat = (lat2 - lat1) * rad;
    let dlng = (lng2 - lng1) * rad;
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlng / 2.0).sin().powi(2);
    6371.0 * 2.0 * a.clamp(0.0, 1.0).sqrt().asin()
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
    use super::{distance_km, response_for};
    #[test]
    fn health_is_healthy() {
        let response = response_for("GET", "/health");
        assert_eq!(response.status, 200);
        assert_eq!(response.body, r#"{"status":"ok"}"#);
    }
    #[test]
    fn readiness_is_healthy_without_redis() {
        assert!(response_for("GET", "/ready").body.contains("ready"));
    }
    #[test]
    fn metrics_expose_service_gauge() {
        assert!(
            response_for("GET", "/metrics")
                .body
                .contains("location_service_up 1")
        );
    }
    #[test]
    fn distance_is_zero_for_same_point() {
        assert!(distance_km(37.0, -122.0, 37.0, -122.0) < 0.001);
    }
    #[test]
    fn unsupported_method_is_rejected() {
        assert_eq!(response_for("POST", "/health").status, 405);
    }

    #[test]
    fn malformed_coordinates_are_rejected() {
        for target in [
            "/",
            "/?lat=NaN&lng=0",
            "/?lat=0&lng=0&radiusKm=inf",
            "/?lat=91&lng=0",
            "/?lat=0&lng=0&radiusKm=abc",
            "/?lat=0&lng=0&radiusKm",
            "/?lat=0&lng=0&radiusKm=",
            "/?lat=0&lng=0&radiusKm=2&radiusKm=3",
            "/?lat=0&lng=0&lng=1",
            "/?lat=0&lng=0&lat=1",
        ] {
            assert_eq!(super::handle_nearby(target).status, 400);
        }
        for body in ["{", r#"{"driverId":"","lat":0,"lng":0,"updatedAt":0}"#] {
            assert_eq!(super::handle_update(body.as_bytes()).status, 400);
        }
        assert!(super::distance_km(45., 0., -45., 180.).is_finite());
    }
    #[test]
    fn location_round_trip() {
        assert_eq!(
            super::handle_nearby("/?lat=12&lng=2&radiusKm=0").status,
            200
        );
        let body = br#"{"driverId":"local","lat":12,"lng":2,"updatedAt":0}"#;
        assert_eq!(super::handle_update(body).status, 200);
        assert!(
            super::handle_nearby("/?lat=12&lng=2")
                .body
                .contains("local")
        );
    }
}
