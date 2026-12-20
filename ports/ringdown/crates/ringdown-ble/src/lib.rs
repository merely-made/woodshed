#![cfg_attr(doctest, doc = include_str!("../tests/doctests.md"))]
pub mod instrument;

use std::time::Duration;

use btleplug::api::{
    Central, CentralEvent, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Manager, Peripheral};
use futures::{Stream, StreamExt};
use ringdown::{handshake::Banner, link::Link, llt2};
use uuid::Uuid;

pub use ringdown_client::{
    ASSUMED_WRITE_LEN, FileInfo, MAX_DRAIN, MAX_FILE_CHUNK, REQUEST_TIMEOUT, Restored, Sent,
    Transport, TransportError, WEDGING_METHODS,
};

pub type Guitar = ringdown_client::Guitar<BtleplugLink>;

trait Ble<T> {
    fn ble(self) -> Result<T, TransportError>;
}

impl<T> Ble<T> for Result<T, btleplug::Error> {
    fn ble(self) -> Result<T, TransportError> {
        self.map_err(|e| TransportError::Link(e.to_string()))
    }
}
const CONNECT_ATTEMPTS: u32 = 3;

const CONNECT_BACKOFF: Duration = Duration::from_millis(800);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchedBy {
    AdvertisedService,
    Name,
}

#[derive(Clone)]
pub struct Found {
    peripheral: Peripheral,
    pub name: Option<String>,
    pub address: String,
    pub matched_by: MatchedBy,
}

impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Found")
            .field("name", &self.name)
            .field("address", &self.address)
            .field("matched_by", &self.matched_by)
            .finish()
    }
}

fn name_looks_like_a_guitar(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.starts_with("h2-") || lower.contains("hyvibe") || lower.starts_with("lag")
}

fn service_uuid() -> Uuid {
    Uuid::parse_str(ringdown::GUITAR_SERVICE).expect("service uuid constant is malformed")
}

fn request_uuid() -> Uuid {
    Uuid::parse_str(ringdown::GUITAR_CHARACTERISTIC_REQUEST)
        .expect("request characteristic uuid constant is malformed")
}

fn response_uuid() -> Uuid {
    Uuid::parse_str(ringdown::GUITAR_CHARACTERISTIC_RESPONSE)
        .expect("response characteristic uuid constant is malformed")
}

pub async fn discover(timeout: Duration) -> Result<Vec<Found>, TransportError> {
    let manager = Manager::new().await.ble()?;
    let adapter = manager
        .adapters()
        .await
        .ble()?
        .into_iter()
        .next()
        .ok_or(TransportError::NoAdapter)?;

    adapter.start_scan(ScanFilter::default()).await.ble()?;

    let mut events = adapter.events().await.ble()?;
    let deadline = tokio::time::Instant::now() + timeout;
    let mut seen = Vec::new();

    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, events.next()).await {
            Ok(Some(CentralEvent::DeviceDiscovered(id)))
            | Ok(Some(CentralEvent::DeviceUpdated(id))) => {
                if seen.iter().any(|f: &Found| f.peripheral.id() == id) {
                    continue;
                }
                if let Ok(peripheral) = adapter.peripheral(&id).await {
                    let props = peripheral.properties().await.ok().flatten();
                    let name = props.as_ref().and_then(|p| p.local_name.clone());

                    let matched_by = if props
                        .as_ref()
                        .map(|p| p.services.contains(&service_uuid()))
                        .unwrap_or(false)
                    {
                        Some(MatchedBy::AdvertisedService)
                    } else if name.as_deref().is_some_and(name_looks_like_a_guitar) {
                        Some(MatchedBy::Name)
                    } else {
                        None
                    };

                    if let Some(matched_by) = matched_by {
                        seen.push(Found {
                            name,
                            address: props
                                .as_ref()
                                .map(|p| p.address.to_string())
                                .unwrap_or_default(),
                            peripheral,
                            matched_by,
                        });
                    }
                }
            }
            Ok(Some(_)) => continue,
            Ok(None) => break,
            Err(_) => break,
        }
    }

    let _ = adapter.stop_scan().await;

    if seen.is_empty() {
        return Err(TransportError::NotFound(timeout));
    }
    Ok(seen)
}

pub struct BtleplugLink {
    peripheral: Peripheral,
    request: Characteristic,
    response: Characteristic,
    notifications: std::pin::Pin<Box<dyn Stream<Item = btleplug::api::ValueNotification> + Send>>,
}

impl Link for BtleplugLink {
    type Error = btleplug::Error;

    async fn write(&self, bytes: &[u8], with_response: bool) -> Result<(), btleplug::Error> {
        let kind = if with_response {
            WriteType::WithResponse
        } else {
            WriteType::WithoutResponse
        };
        self.peripheral.write(&self.request, bytes, kind).await
    }

    async fn read_response(&self) -> Result<Vec<u8>, btleplug::Error> {
        self.peripheral.read(&self.response).await
    }

    async fn next_notification(&mut self, within: Duration) -> Option<Vec<u8>> {
        if within.is_zero() {
            return None;
        }
        let note = tokio::time::timeout(within, self.notifications.next())
            .await
            .ok()
            .flatten()?;
        Some(note.value)
    }

    async fn disconnect(self) -> Result<(), btleplug::Error> {
        self.peripheral.disconnect().await
    }
}

pub async fn connect(found: &Found) -> Result<Guitar, TransportError> {
    connect_with_retries(found, CONNECT_ATTEMPTS).await
}

pub async fn connect_with_retries(found: &Found, attempts: u32) -> Result<Guitar, TransportError> {
    let mut last = None;
    for attempt in 1..=attempts.max(1) {
        match connect_once(found).await {
            Ok(guitar) => return Ok(guitar),
            Err(e) => {
                if attempt < attempts {
                    eprintln!(
                        "      connect attempt {attempt} failed ({e}); retrying in {:?}",
                        CONNECT_BACKOFF
                    );
                    tokio::time::sleep(CONNECT_BACKOFF).await;
                }
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or(TransportError::NoAdapter))
}

async fn connect_once(found: &Found) -> Result<Guitar, TransportError> {
    let peripheral = found.peripheral.clone();
    if !peripheral.is_connected().await.ble()? {
        peripheral.connect().await.ble()?;
    }
    peripheral.discover_services().await.ble()?;

    let characteristics = peripheral.characteristics();
    let request = characteristics
        .iter()
        .find(|c| c.uuid == request_uuid())
        .cloned()
        .ok_or(TransportError::MissingCharacteristic("request"))?;
    let response = characteristics
        .iter()
        .find(|c| c.uuid == response_uuid())
        .cloned()
        .ok_or(TransportError::MissingCharacteristic("response"))?;

    peripheral.subscribe(&response).await.ble()?;
    let notifications = peripheral.notifications().await.ble()?;

    let transport = match peripheral.read(&response).await {
        Ok(raw) => Banner::parse(&String::from_utf8_lossy(&raw))
            .filter(|b| llt2::selects_llt2(b.stm, b.esp))
            .map(|_| Transport::Llt2)
            .unwrap_or(Transport::Llt),
        Err(_) => Transport::Llt,
    };

    Ok(Guitar::over(
        BtleplugLink {
            peripheral,
            request,
            response,
            notifications,
        },
        transport,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uuid_constants_parse() {
        let _ = service_uuid();
        let _ = request_uuid();
        let _ = response_uuid();
    }

    #[test]
    fn the_uuids_are_distinct() {
        assert_ne!(request_uuid(), response_uuid());
        assert_ne!(service_uuid(), request_uuid());
    }

    #[test]
    fn the_manuals_bt_id_example_is_recognised() {
        assert!(name_looks_like_a_guitar("H2-SE614"));
        assert!(name_looks_like_a_guitar("h2-se614"));
        assert!(name_looks_like_a_guitar("  H2-ABC123  "));
    }

    #[test]
    fn other_product_spellings_are_recognised() {
        assert!(name_looks_like_a_guitar("HyVibe"));
        assert!(name_looks_like_a_guitar("LAG HyVibe"));
        assert!(name_looks_like_a_guitar("Lag-Guitar"));
    }

    #[test]
    fn unrelated_devices_are_not_matched() {
        for name in ["AirPods", "Galaxy Buds", "MX Master 3", "", "Bose QC45"] {
            assert!(
                !name_looks_like_a_guitar(name),
                "{name} should not look like a guitar"
            );
        }
    }
}
