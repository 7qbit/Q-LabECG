//! Liest die Kardia 6L und verteilt Live-Daten an lokale Clients.
//! Technisches Experiment, kein Medizinprodukt.
use std::{os::unix::fs::PermissionsExt, time::Duration};

use anyhow::{bail, Context, Result};
use bluer::{gatt::remote::Characteristic, Adapter, AdapterEvent, Device, Uuid};
use ecg_core::{filter::Monitor, live::Message, protocol, rate::RateDetector};
use futures::{pin_mut, StreamExt};
use tokio::{io::AsyncWriteExt, net::UnixListener, sync::broadcast, time::timeout};

const SILENCE: Duration = Duration::from_secs(3);

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let (tx, _) = broadcast::channel::<Message>(256);
    serve(tx.clone()).await?;
    let adapter = bluer::Session::new().await?.default_adapter().await?;
    adapter.set_powered(true).await?;
    loop {
        let _ = tx.send(Message::Searching);
        if let Err(error) = session(&adapter, &tx).await {
            eprintln!("Verbindung: {error:#}");
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn serve(tx: broadcast::Sender<Message>) -> Result<()> {
    let path = ecg_core::live::SOCKET;
    let _ = tokio::fs::remove_file(path).await;
    let listener = UnixListener::bind(path).with_context(|| format!("Socket {path}"))?;
    // Nur Dienstbenutzer und Gruppe: die Daten sind Gesundheitsdaten
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut rx = tx.subscribe();
            tokio::spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(message) => {
                            if stream.write_all(format!("{message}\n").as_bytes()).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
        }
    });
    Ok(())
}

/// Wartet, bis eine Kardia sendet (nur bei berührten Elektroden).
async fn find(adapter: &Adapter) -> Result<(Device, String)> {
    let events = adapter.discover_devices_with_changes().await?;
    pin_mut!(events);
    while let Some(event) = events.next().await {
        let AdapterEvent::DeviceAdded(address) = event else { continue };
        let device = adapter.device(address)?;
        if device.rssi().await?.is_none() {
            continue;
        }
        if let Some(name) = device.name().await?.filter(|n| n.starts_with("Kardia")) {
            return Ok((device, name));
        }
    }
    bail!("Suche beendet")
}

async fn characteristic(device: &Device, uuid: u128) -> Result<Characteristic> {
    for service in device.services().await? {
        for c in service.characteristics().await? {
            if c.uuid().await? == Uuid::from_u128(uuid) {
                return Ok(c);
            }
        }
    }
    bail!("Merkmal {} fehlt", Uuid::from_u128(uuid))
}

async fn session(adapter: &Adapter, tx: &broadcast::Sender<Message>) -> Result<()> {
    let (device, name) = find(adapter).await?;
    if !device.is_paired().await? {
        bail!("Gerät ist nicht gekoppelt (siehe README)");
    }
    let result = stream(&device, &name, tx).await;
    let _ = device.disconnect().await;
    result
}

async fn stream(device: &Device, name: &str, tx: &broadcast::Sender<Message>) -> Result<()> {
    timeout(Duration::from_secs(20), device.connect()).await.context("Zeitüberschreitung")??;
    let battery = match characteristic(device, protocol::BATTERY_UUID).await {
        Ok(c) => c.read().await.ok().and_then(|v| v.first().copied()),
        Err(_) => None,
    };
    let command = characteristic(device, protocol::COMMAND_UUID).await?;
    let ecg = characteristic(device, protocol::ECG_UUID).await?;

    // Reihenfolge: Indications, Kommando, erst dann EKG-Notifications
    let replies = command.notify().await?;
    pin_mut!(replies);
    command.write(&protocol::start_command(name)).await?;
    let packets = ecg.notify().await?;
    pin_mut!(packets);
    let _ = tx.send(Message::Connected { battery });

    let fs = protocol::SAMPLE_RATE_HZ as f32;
    let (mut filter, mut detector, mut since_report) = (Monitor::new(fs), RateDetector::new(fs), 0);
    while let Some(payload) = timeout(SILENCE, packets.next()).await.context("keine Daten mehr")? {
        let Some(pairs) = protocol::decode(&payload) else { continue };
        for &(_, ii) in &pairs {
            detector.step(filter.step(f32::from(ii)));
        }
        since_report += pairs.len();
        let _ = tx.send(Message::Samples(pairs));
        if since_report >= protocol::SAMPLE_RATE_HZ as usize {
            since_report = 0;
            let _ = tx.send(Message::Rhythm(detector.rhythm()));
        }
    }
    Ok(())
}
