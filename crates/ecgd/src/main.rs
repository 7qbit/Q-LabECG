//! Liest die Kardia 6L und verteilt Live-Daten an lokale Clients.
//! Technisches Experiment, kein Medizinprodukt.
use std::{
    os::unix::fs::PermissionsExt,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{bail, Context, Result};
use bluer::{gatt::remote::Characteristic, Adapter, AdapterEvent, Device, Uuid};
use ecg_core::{
    filter::Monitor,
    live::{Command, Message},
    protocol,
    quality::ContactMonitor,
    rate::RateDetector,
};
use futures::{pin_mut, StreamExt};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixListener,
    signal::unix::{signal, SignalKind},
    sync::{broadcast, watch},
    time::timeout,
};

const SILENCE: Duration = Duration::from_secs(5);

/// Wunsch der Anzeige.
#[derive(Clone, Copy, PartialEq)]
struct Control {
    run: bool,
    single_lead: bool,
    power_off: bool,
}

/// Ausgang zu allen Clients; der letzte Status wird neuen Clients nachgereicht.
#[derive(Clone)]
struct Hub {
    events: broadcast::Sender<Message>,
    status: Arc<Mutex<Message>>,
    control: watch::Sender<Control>,
}

impl Hub {
    fn send(&self, message: Message) {
        let _ = self.events.send(message);
    }

    fn set_status(&self, message: Message) {
        *self.status.lock().expect("Status") = message.clone();
        self.send(message);
    }

    fn apply(&self, command: Command) {
        self.control.send_if_modified(|c| {
            let before = *c;
            match command {
                Command::Start => c.run = true,
                Command::Stop => c.run = false,
                Command::SingleLead(single) => c.single_lead = single,
                Command::PowerOff => {
                    c.run = false;
                    c.power_off = true;
                }
            }
            *c != before
        });
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let hub = Hub {
        events: broadcast::channel(256).0,
        status: Arc::new(Mutex::new(Message::Searching)),
        control: watch::Sender::new(Control { run: true, single_lead: false, power_off: false }),
    };
    serve(hub.clone()).await?;
    let adapter = bluer::Session::new().await?.default_adapter().await?;
    adapter.set_powered(true).await?;
    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        result = run(&adapter, &hub) => result,
        _ = terminate.recv() => release(&adapter).await,
    }
}

/// Trennt eine noch verbundene Kardia. Verbunden sendet sie keine Werbesignale
/// und würde bei der Suche nie gefunden.
async fn release(adapter: &Adapter) -> Result<()> {
    for address in adapter.device_addresses().await? {
        let device = adapter.device(address)?;
        let kardia = device.name().await?.is_some_and(|n| n.starts_with("Kardia"));
        if kardia && device.is_connected().await? {
            device.disconnect().await?;
        }
    }
    Ok(())
}

async fn run(adapter: &Adapter, hub: &Hub) -> Result<()> {
    let mut control = hub.control.subscribe();
    let mut lost = false;
    loop {
        if !control.borrow_and_update().run {
            hub.set_status(Message::Idle { lost });
            let wish = *control.wait_for(|c| c.run || c.power_off).await?;
            if wish.power_off {
                return power_off(adapter).await;
            }
        }
        lost = false;
        hub.set_status(Message::Searching);
        let stopped = async { control.wait_for(|c| !c.run).await.map(drop) };
        tokio::select! {
            result = session(adapter, hub) => match result {
                // Nach bestehender Messung nicht von selbst neu verbinden
                Ok(()) => {
                    lost = true;
                    hub.apply(Command::Stop);
                }
                Err(error) => {
                    eprintln!("Verbindung: {error:#}");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            },
            result = stopped => result?,
        }
    }
}

/// Erst die Kardia freigeben, dann das System herunterfahren (Rechte: polkit-Regel).
async fn power_off(adapter: &Adapter) -> Result<()> {
    release(adapter).await?;
    let status = tokio::process::Command::new("systemctl").arg("poweroff").status().await?;
    if !status.success() {
        bail!("Herunterfahren abgelehnt: {status}");
    }
    std::future::pending().await
}

async fn serve(hub: Hub) -> Result<()> {
    let path = ecg_core::live::SOCKET;
    let _ = tokio::fs::remove_file(path).await;
    let listener = UnixListener::bind(path).with_context(|| format!("Socket {path}"))?;
    // Nur Dienstbenutzer und Gruppe: die Daten sind Gesundheitsdaten
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (reader, mut writer) = stream.into_split();
            let mut rx = hub.events.subscribe();
            let current = hub.status.lock().expect("Status").clone();
            tokio::spawn(async move {
                let mut message = current;
                loop {
                    if writer.write_all(format!("{message}\n").as_bytes()).await.is_err() {
                        break;
                    }
                    message = loop {
                        match rx.recv().await {
                            Ok(next) => break next,
                            Err(broadcast::error::RecvError::Lagged(_)) => {}
                            Err(broadcast::error::RecvError::Closed) => return,
                        }
                    };
                }
            });
            let hub = hub.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(reader).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(command) = Command::parse(&line) {
                        hub.apply(command);
                    }
                }
            });
        }
    });
    Ok(())
}

/// Wartet, bis eine Kardia sendet (nur bei berührten Elektroden).
async fn find(adapter: &Adapter) -> Result<(Device, String)> {
    release(adapter).await?;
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

/// `Ok` heißt: Es wurde gemessen und das Signal ging verloren.
async fn session(adapter: &Adapter, hub: &Hub) -> Result<()> {
    let (device, name) = find(adapter).await?;
    if !device.is_paired().await? {
        bail!("Gerät ist nicht gekoppelt (siehe README)");
    }
    // Wird auch beim Abbruch durch "Stop" ausgeführt
    let _guard = Disconnect(Some(device.clone()));
    stream(&device, &name, hub).await
}

struct Disconnect(Option<Device>);

impl Drop for Disconnect {
    fn drop(&mut self) {
        if let Some(device) = self.0.take() {
            tokio::spawn(async move {
                let _ = device.disconnect().await;
            });
        }
    }
}

async fn stream(device: &Device, name: &str, hub: &Hub) -> Result<()> {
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
    hub.set_status(Message::Connected { battery });

    let fs = protocol::SAMPLE_RATE_HZ;
    let control = hub.control.subscribe();
    let mut single = control.borrow().single_lead;
    let fresh = || (Monitor::new(fs as f32), RateDetector::new(fs as f32), ContactMonitor::new(fs));
    let (mut filter, mut detector, mut contact) = fresh();
    let mut since_report = 0;
    while let Ok(Some(payload)) = timeout(SILENCE, packets.next()).await {
        let Some(pairs) = protocol::decode(&payload) else { continue };
        if control.borrow().single_lead != single {
            single = !single;
            (filter, detector, contact) = fresh();
        }
        let (mut beat, mut lost) = (false, false);
        for &(i, ii) in &pairs {
            let raw = if single { i } else { ii };
            let filtered = filter.step(f32::from(raw));
            let detected = detector.step(filtered);
            beat |= detected;
            lost |= contact.step(raw, filtered, detected);
        }
        since_report += pairs.len();
        hub.send(Message::Samples(pairs));
        if beat {
            hub.send(Message::Beat);
        }
        if since_report >= fs as usize {
            since_report = 0;
            hub.send(Message::Rhythm(detector.rhythm()));
        }
        if lost {
            break;
        }
    }
    Ok(())
}
