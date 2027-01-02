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
    live::{Command, Message},
    pipeline::Signal,
    protocol,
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
    patient: bool,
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
                Command::Patient(patient) => c.patient = patient,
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
        status: Arc::new(Mutex::new(Message::Idle { lost: false })),
        control: watch::Sender::new(Control { run: false, single_lead: false, power_off: false, patient: false }),
    };
    serve(hub.clone()).await?;
    let adapter = bluer::Session::new().await?.default_adapter().await?;
    power_on(&adapter).await?;
    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        result = run(&adapter, &hub) => result,
        _ = terminate.recv() => release(&adapter).await,
    }
}

/// Direkt nach dem Booten meldet BlueZ den Adapter kurz als belegt.
async fn power_on(adapter: &Adapter) -> Result<()> {
    for _ in 0..20 {
        if adapter.set_powered(true).await.is_ok() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    adapter.set_powered(true).await.context("Bluetooth einschalten")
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
    // jede Fehlermeldung nur beim ersten Mal: die Schleife wiederholt jede Sekunde
    let mut reported = String::new();
    // Nach dem Start wird erst auf "Live" gewartet. Eine noch verbundene Kardia freigeben,
    // sonst bleibt sie für andere Geräte (z. B. das Handy) unsichtbar.
    if let Err(error) = release(adapter).await {
        eprintln!("Trennen: {error:#}");
    }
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
                    reported.clear();
                    lost = true;
                    hub.apply(Command::Stop);
                }
                Err(error) => {
                    let text = format!("{error:#}");
                    if text != reported {
                        eprintln!("Verbindung: {text}");
                        reported = text;
                    }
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

    let control = hub.control.subscribe();
    let mut single = control.borrow().single_lead;
    let mut signal = Signal::new(single);
    let mut blocked = false;
    let mut logged: Option<std::time::Instant> = None;
    while let Ok(Some(payload)) = timeout(SILENCE, packets.next()).await {
        let Some(pairs) = protocol::decode(&payload) else { continue };
        if control.borrow().single_lead != single {
            single = !single;
            signal = Signal::new(single);
        }
        signal.set_patient(control.borrow().patient);
        let output = signal.push(&pairs);
        output.messages.into_iter().for_each(|m| hub.send(m));
        // Beginn einer Störung mit Kennzahlen zum Nachstellen der Schwellen, höchstens einmal je Minute
        if let Some(window) = output.window {
            if window.blocked && !blocked && logged.is_none_or(|at| at.elapsed() >= Duration::from_secs(60)) {
                logged = Some(std::time::Instant::now());
                eprintln!("Störung: offen={} I={:?} II={:?}", window.open, window.stats[0], window.stats[1]);
            }
            blocked = window.blocked;
        }
        if output.lost {
            break;
        }
    }
    Ok(())
}
